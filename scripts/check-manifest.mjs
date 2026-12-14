import {readFileSync} from 'node:fs';
import {strict as assert} from 'node:assert';

// Inspect the Windows loader's RT_MANIFEST resource, not a string elsewhere
// in the executable. Detect missing or duplicate CREATEPROCESS_MANIFEST_RESOURCE_ID.
const image=readFileSync(process.argv[2]||'src-tauri/target/release/ltv-tgproxy.exe');
const u16=offset=>image.readUInt16LE(offset);
const u32=offset=>image.readUInt32LE(offset);
const pe=u32(0x3c);
assert.equal(u32(pe),0x4550,'Expected a PE executable');
const opt=pe+24;
assert.equal(u16(opt),0x20b,'Expected a 64-bit executable');
const sections=opt+u16(pe+20);
function offsetOf(rva){
  for(let i=0;i<u16(pe+6);i++){
    const s=sections+i*40;
    const relative=rva-u32(s+12);
    if(relative>=0&&relative<u32(s+16))return u32(s+20)+relative;
  }
  throw Error('Invalid Windows resource section');
}
const resources=offsetOf(u32(opt+112+2*8));
function items(dir){
  return Array.from({length:u16(dir+12)+u16(dir+14)},(_,i)=>{
    const start=dir+16+i*8;
    const addr=u32(start+4);
    return {id:u32(start),dir:!!(addr>>>31),offset:resources+(addr&0x7fffffff)};
  });
}
const manifests=items(resources).filter(e=>e.id===24&&e.dir)
  .flatMap(e=>items(e.offset)).filter(e=>e.id===1&&e.dir)
  .flatMap(e=>items(e.offset));
assert.equal(manifests.length,1,'Expected exactly one application manifest');
const entry=manifests[0].offset;
const start=offsetOf(u32(entry));
const xml=image.subarray(start,start+u32(entry+4)).toString('utf8');
const ok=(xml.match(/<assemblyIdentity\b[^>]*>/gi)||[]).some(tag=>
  /name\s*=\s*['"]Microsoft\.Windows\.Common-Controls['"]/i.test(tag)&&
  /version\s*=\s*['"]6\.0\.0\.0['"]/.test(tag));
assert.ok(ok,'Common-Controls v6 is required by TaskDialogIndirect');
console.log('Verified RT_MANIFEST 1: Common-Controls 6.0.0.0');
