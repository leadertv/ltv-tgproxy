import { readFileSync, writeFileSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
// IP Geolocation by DB-IP, https://db-ip.com, CC BY 4.0.
// Convert the country CSV into ordered IPv4 start points and two-letter codes.
const csv=gunzipSync(readFileSync(process.argv[2])).toString().trim().split(/\r?\n/);
const out=Buffer.alloc(csv.length*6);
let n=0, next=0;
for(const line of csv){
  const [lo,hi,code]=line.split(',');
  if(lo.includes(':'))continue;
  const number=ip=>ip.split('.').reduce((n,x)=>n*256+Number(x),0);
  if(number(lo)!==next||!/^[A-Z]{2}$/.test(code)) throw Error('Unexpected range');
  next=number(hi)+1;
  out.writeUInt32BE(number(lo),n);
  out.write(code,n+4,2,'ascii');n+=6;
}
if(next!==2**32)throw Error('Missing ranges');
writeFileSync('src-tauri/countries.bin',out.subarray(0,n));
