//! Wrap only the random profile key with the OS, never the entire proxy list.
#[cfg(windows)]
fn dpapi(input: &[u8], protect: bool) -> Result<Vec<u8>, ()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    use zeroize::Zeroize;
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(|_| ())?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // Both calls only read the input. DPAPI owns the returned allocation until LocalFree.
    unsafe {
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        let ok = if protect {
            CryptProtectData(&data, null(), null(), null(), null(), flags, &mut out)
        } else {
            CryptUnprotectData(&data, null_mut(), null(), null(), null(), flags, &mut out)
        };
        if ok == 0 || out.pbData.is_null() {
            return Err(());
        }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = bytes.to_vec();
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

#[cfg(windows)]
pub fn wrap_key(input: &[u8]) -> Result<Vec<u8>, ()> {
    dpapi(input, true)
}
#[cfg(windows)]
pub fn unwrap_key(input: &[u8]) -> Result<Vec<u8>, ()> {
    dpapi(input, false)
}

#[cfg(target_os = "android")]
mod android {
    use jni::{
        errors::Result as JniResult,
        objects::{JByteArray, JObject, JValue},
        JNIEnv, JavaVM,
    };

    fn generate<'a>(
        env: &mut JNIEnv<'a>,
        alias: &JObject,
        provider: &JObject,
    ) -> JniResult<JObject<'a>> {
        let builder = env.new_object(
            "android/security/keystore/KeyGenParameterSpec$Builder",
            "(Ljava/lang/String;I)V",
            &[alias.into(), JValue::Int(1 | 2)],
        )?;
        for (method, name) in [
            ("setBlockModes", "GCM"),
            ("setEncryptionPaddings", "NoPadding"),
        ] {
            let value = env.new_string(name)?;
            let values = env.new_object_array(1, "java/lang/String", value)?;
            env.call_method(
                &builder,
                method,
                "([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
                &[(&values).into()],
            )?;
        }
        env.call_method(
            &builder,
            "setKeySize",
            "(I)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
            &[JValue::Int(256)],
        )?;
        let spec = env
            .call_method(
                builder,
                "build",
                "()Landroid/security/keystore/KeyGenParameterSpec;",
                &[],
            )?
            .l()?;
        let algorithm = env.new_string("AES")?;
        let generator = env
            .call_static_method(
                "javax/crypto/KeyGenerator",
                "getInstance",
                "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",
                &[(&algorithm).into(), provider.into()],
            )?
            .l()?;
        env.call_method(
            &generator,
            "init",
            "(Ljava/security/spec/AlgorithmParameterSpec;)V",
            &[(&spec).into()],
        )?;
        env.call_method(generator, "generateKey", "()Ljavax/crypto/SecretKey;", &[])?
            .l()
    }

    fn crypt(env: &mut JNIEnv, input: &[u8], encrypt: bool) -> JniResult<Vec<u8>> {
        let provider = env.new_string("AndroidKeyStore")?;
        let alias = env.new_string("ru.leadertv.tgproxy.profile.v1")?;
        let store = env
            .call_static_method(
                "java/security/KeyStore",
                "getInstance",
                "(Ljava/lang/String;)Ljava/security/KeyStore;",
                &[(&provider).into()],
            )?
            .l()?;
        env.call_method(
            &store,
            "load",
            "(Ljava/security/KeyStore$LoadStoreParameter;)V",
            &[(&JObject::null()).into()],
        )?;
        let mut key = env
            .call_method(
                &store,
                "getKey",
                "(Ljava/lang/String;[C)Ljava/security/Key;",
                &[(&alias).into(), (&JObject::null()).into()],
            )?
            .l()?;
        if key.is_null() && encrypt {
            key = generate(env, &alias, &provider)?;
        }
        if key.is_null() {
            return Err(jni::errors::Error::NullPtr("missing profile key"));
        }
        let mode = env.new_string("AES/GCM/NoPadding")?;
        let cipher = env
            .call_static_method(
                "javax/crypto/Cipher",
                "getInstance",
                "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
                &[(&mode).into()],
            )?
            .l()?;
        let mut result = Vec::new();
        let data = if encrypt {
            env.call_method(
                &cipher,
                "init",
                "(ILjava/security/Key;)V",
                &[JValue::Int(1), (&key).into()],
            )?;
            let iv = env.call_method(&cipher, "getIV", "()[B", &[])?.l()?;
            result = env.convert_byte_array(JByteArray::from(iv))?;
            input
        } else {
            let iv = env.byte_array_from_slice(&input[..12])?;
            let spec = env.new_object(
                "javax/crypto/spec/GCMParameterSpec",
                "(I[B)V",
                &[JValue::Int(128), (&iv).into()],
            )?;
            env.call_method(
                &cipher,
                "init",
                "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V",
                &[JValue::Int(2), (&key).into(), (&spec).into()],
            )?;
            &input[12..]
        };
        let bytes = env.byte_array_from_slice(data)?;
        let out = env
            .call_method(cipher, "doFinal", "([B)[B", &[(&bytes).into()])?
            .l()?;
        result.extend(env.convert_byte_array(JByteArray::from(out))?);
        Ok(result)
    }

    pub fn run(input: &[u8], encrypt: bool) -> Result<Vec<u8>, ()> {
        if input.len() != if encrypt { 32 } else { 60 } {
            return Err(());
        }
        // Tao initializes this VM before Tauri starts. Attach the current worker for this call only.
        let vm = unsafe { JavaVM::from_raw(ndk_context::android_context().vm().cast()) }
            .map_err(|_| ())?;
        let mut env = vm.attach_current_thread().map_err(|_| ())?;
        let result = env.with_local_frame(48, |env| crypt(env, input, encrypt));
        if result.is_err() {
            let _ = env.exception_clear();
        }
        result.map_err(|_| ())
    }
}

#[cfg(target_os = "android")]
pub fn wrap_key(input: &[u8]) -> Result<Vec<u8>, ()> {
    android::run(input, true)
}
#[cfg(target_os = "android")]
pub fn unwrap_key(input: &[u8]) -> Result<Vec<u8>, ()> {
    android::run(input, false)
}
