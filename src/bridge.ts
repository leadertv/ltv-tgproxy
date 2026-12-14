import { invoke,isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open, save } from '@tauri-apps/plugin-dialog';
import { stat, readTextFile,writeTextFile,writeFile } from '@tauri-apps/plugin-fs';
import { defaults, type State } from './model';
export const native=isTauri(), mobile=/Android/i.test(navigator.userAgent);
export const win=native&&!mobile?getCurrentWindow():null;
export async function restore():Promise<State>{
  const data=native?await invoke<string|null>('load_state'):localStorage.getItem('tgproxy');
  return {...defaults(),...JSON.parse(data||'{}')};
}
let pending=Promise.resolve();
export function persist(s:State){
  const data=JSON.stringify(s);
  pending=pending.catch(()=>{}).then(async()=>{
    if(native)await invoke('save_state',{data});
    else localStorage.setItem('tgproxy',data);
  });
  return pending;
}
export async function readList(){
  const path=await open({multiple:false,filters:[{name:'Прокси',extensions:['txt','html','json']}]});
  if(!path)return '';
  if((await stat(path)).size>4194304)throw Error('Лимит файла 4 МБ');
  return readTextFile(path);
}
export async function saveFile(name:string,data:Uint8Array|string){
  const path=await save({defaultPath:name,filters:[{name,extensions:[name.split('.').pop()!]}]});
  if(!path)return false;
  if(typeof data==='string')await writeTextFile(path,data);
  else await writeFile(path,data);
  return true;
}
