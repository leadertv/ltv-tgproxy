<script lang="ts">
  import {invoke} from '@tauri-apps/api/core';
  import {Download,Upload,LockKeyhole,Check} from '@lucide/svelte';
  import {makeBackup,readBackup,restoreBackup,type State,type Backup,type ProxyInfo} from './model';
  import {readBackupFile,saveFile} from './bridge';

  export let state:State;
  export let busy=false;
  export let finish:(next?:State)=>Promise<void>;
  export let back:()=>void;
  let importing=false,password='',repeat='',error='';
  let preview:Backup|undefined,parsed:ProxyInfo[]=[];
  function reset(read:boolean){
    importing=read;password='';repeat='';error='';preview=undefined;parsed=[];
  }
  async function submit(){
    if(busy)return;
    error='';busy=true;
    try{
      if(preview){
        await finish(restoreBackup(state,preview,parsed,Date.now()));
      }else if(importing){
        const data=await readBackupFile();
        if(data===null)return;
        const plain=await invoke<string>('import_backup',{data,password});
        const file=readBackup(JSON.parse(plain));
        parsed=await invoke<ProxyInfo[]>('validate_favorites',{links:file.favorites.map(p=>p.link)});
        password='';preview=file;
      }else{
        if(Array.from(password).length<10||!password.trim())throw Error('Придумай пароль от 10 символов.');
        if(password!==repeat)throw Error('Пароли не совпадают.');
        const file=makeBackup(state,Date.now());
        const data=await invoke<string>('export_backup',{password,data:JSON.stringify(file)});
        const date=new Date().toISOString().slice(0,10);
        if(await saveFile('LTV-TGProxy-'+date+'.ltvb',data))await finish();
      }
    }catch(e){error=e instanceof Error?e.message:String(e)}
    finally{busy=false}
  }
</script>
<h2>Резервная копия</h2>
<div class="tabs">
  <button class:chosen={!importing} disabled={busy} on:click={()=>reset(false)}>Создать</button>
  <button class:chosen={importing} disabled={busy} on:click={()=>reset(true)}>Восстановить</button>
</div>
<form on:submit|preventDefault={submit}>
  {#if preview}
    <div class="setting">Дата копии <strong>{new Date(preview.created).toLocaleString('ru-RU')}</strong></div>
    <div class="setting">Избранное <strong>{preview.favorites.length} в копии</strong></div>
    <div class="setting">Источники <strong>{preview.sources.length}</strong></div>
    <div class="setting">Проверка при запуске <strong>{preview.options.onStart?'Включена':'Выключена'}</strong></div>
    <div class="setting">Проверка по таймеру <strong>{preview.options.interval?preview.options.interval+' мин':'Выключена'}</strong></div>
    <p class="note">Настройки и источники заменятся данными из копии. Текущий список, названия и избранное сохранятся. Новые избранные прокси появятся без проверки.</p>
    {#if preview.sources.length}
      <details><summary>Посмотреть источники</summary>
        {#each preview.sources as p}<div class="setting">{new URL(p.url).hostname}<small>{p.enabled?'Включён':'Выключен'}</small></div>{/each}
      </details>
    {/if}
  {:else}
    {#if importing}
      <p class="note">Введи пароль и выбери файл .ltvb. Перед восстановлением можно проверить содержимое копии.</p>
    {:else}
      <p class="note">В копию войдут настройки, источники и избранное ({state.rows.filter(r=>r.favorite).length}). Список проверок останется на устройстве.</p>
    {/if}
    <label class="password"><span><LockKeyhole size={15}/>{importing?'Пароль от копии':'Пароль от 10 символов'}</span>
      <input type="password" maxlength="160" autocomplete={importing?'current-password':'new-password'} bind:value={password} disabled={busy} required/>
    </label>
    {#if !importing}
      <label class="password">Повтори пароль<input type="password" maxlength="160" autocomplete="new-password" bind:value={repeat} disabled={busy} required/></label>
      <p class="note">Копию можно открыть на другом устройстве. Без пароля восстановить её не получится.</p>
    {/if}
  {/if}
  {#if error}<p class="note error" role="alert">{error}</p>{/if}
  <div class="row btns">
    <button type="button" class="soft" disabled={busy} on:click={back}>Отмена</button>
    <button type="submit" class="primary" disabled={busy}>
      {#if busy}Подожди…
      {:else if preview}<Check size={16}/>Восстановить
      {:else if importing}<Upload size={16}/>Выбрать файл
      {:else}<Download size={16}/>Сохранить{/if}
    </button>
  </div>
</form>
<style>
  .password{display:grid;gap:6px;margin-top:12px;font-size:14px}
  .password span{display:flex;align-items:center;gap:6px}
  .password input{width:100%}
  summary{cursor:pointer;color:var(--muted)}
  .btns button{min-width:0;white-space:normal;overflow-wrap:anywhere;padding:8px;line-height:1.2}
  @media(max-width:420px){.btns{flex-direction:column-reverse}.btns button{width:100%}}
</style>
