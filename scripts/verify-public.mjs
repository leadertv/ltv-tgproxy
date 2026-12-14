import {execFileSync} from 'node:child_process';
import {readFileSync,existsSync} from 'node:fs';
const git=(...args)=>execFileSync('git',args,{maxBuffer:64*1024*1024});
const card=existsSync('.env.local')?readFileSync('.env.local','utf8').match(/^VITE_DONATION_CARD=(.+)$/m)?.[1].replace(/\D/g,''):'';
const files=git('ls-files','-z').toString().split('\0').filter(Boolean);
for(const file of files){
  if(/(^|\/)(?:\.env(?!\.example$)|release\/|target\/|gen\/|node_modules\/|dist\/|\.build\/)|\.(?:p12|pwd|jks|pem|apk|exe|sqlite3|zip)$/i.test(file))throw Error('Excluded file '+file);
  const bytes=git('show',':'+file);
  if(bytes.includes('-----BEGIN '+'PRIVATE KEY-----'))throw Error('Private key in '+file);
  if(card&&card!=='0000000000000000'&&(bytes.includes(card)||bytes.includes(card.match(/.{4}/g).join(' '))||bytes.includes(Buffer.from(card,'utf16le'))))throw Error('Release-only information in '+file);
}
console.log('Public files checked:',files.length);
