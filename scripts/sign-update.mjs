import {createHash, createPublicKey, generateKeyPairSync, sign, verify} from 'node:crypto';
import {createReadStream, existsSync, mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import {basename, dirname, join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {homedir} from 'node:os';

const root=fileURLToPath(new URL('../',import.meta.url));
const privateFile=process.env.TGPROXY_SIGNING_KEY || join(homedir(),'.ltv-tgproxy-signing','update.pem');
const publicFile=join(root,'src-tauri','update.pub');
const publicBytes=key=>Buffer.from(key.export({format:'jwk'}).x,'base64url');
if(process.argv[2]==='--init'){
  if(existsSync(publicFile)||existsSync(privateFile))throw Error('Signing key already exists');
  const {publicKey,privateKey}=generateKeyPairSync('ed25519');
  mkdirSync(dirname(privateFile),{recursive:true,mode:0o700});
  writeFileSync(privateFile,privateKey.export({type:'pkcs8',format:'pem'}),{mode:0o600,flag:'wx'});
  writeFileSync(publicFile,publicBytes(publicKey).toString('hex')+'\n',{flag:'wx'});
  console.log('Created the Ed25519 update key. Back up the private key outside the repository.');
  process.exit(0);
}

const {version}=JSON.parse(readFileSync(join(root,'src-tauri','tauri.conf.json')));
const archive=join(root,'release',`LTV-TGProxy-${version}-win64-portable.zip`);
const key=readFileSync(privateFile);
const pub=createPublicKey(key);
if(publicBytes(pub).toString('hex')!==readFileSync(publicFile,'utf8').trim())throw Error('Signing key mismatch');
const hash=createHash('sha256');
for await(const chunk of createReadStream(archive)) hash.update(chunk);
const digest=hash.digest('hex');
const message=Buffer.from(basename(archive)+'\n'+digest+'\n');
const signature=sign(null,message,key);
if(!verify(null,message,pub,signature))throw Error('Invalid signature');
writeFileSync(archive+'.sig',signature);
writeFileSync(join(root,'release','SHA256SUMS.txt'),digest+'  '+basename(archive)+'\n');
console.log('Verified',basename(archive),digest);
