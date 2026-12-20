import sources from './sources.json' with {type:'json'};
export type ProxyInfo={link:string;host:string;port:number;kind:'MTProto'|'SOCKS5'};
export type Row=ProxyInfo & {
  origin:string;first:number;seen:number;checked:number;lastGood:number;
  ms:number|null;country:string;history:boolean[];favorite:boolean;name:string;manual:boolean;
  favoriteOnly?:boolean;
};
export type SourceStats={at:number;found:number;unique:number;checked:number;working:number};
export type Provider={url:string;name:string;enabled:boolean;status?:string;count?:number;stats?:SourceStats};
export type State={
  theme:'dark'|'light'|'cute';system:boolean;tray:boolean;sound:boolean;
  onStart:boolean;updates:boolean;interval:number;parallel:number;timeout:number;
  retries:number;limit:number;maximum:number;protocol:string;mode:'best'|'recent'|'all'|'working';
  schema:number;sources:Provider[];rows:Row[];refreshed:number;only:boolean;
};
export const MAX_SOURCES=24,MAX_SCAN=4000;
export function defaults():State{
  return {schema:1,theme:'dark',system:false,tray:false,sound:false,onStart:false,updates:true,
    interval:0,parallel:10,timeout:4,retries:0,limit:100,maximum:0,protocol:'',
    mode:'best',sources:structuredClone(sources),rows:[],refreshed:0,only:true};
}
export function withDefaults(existing:Provider[],since=-1):Provider[]{
  const known=new Set(existing.map(p=>p.url));
  const missing=sources.filter(p=>(p.introduced??0)>since&&!known.has(p.url));
  return [...existing,...structuredClone(missing.slice(0,Math.max(0,MAX_SOURCES-existing.length)))];
}

export function loadProfile(data:Partial<State>):State{
  const initial=defaults();
  const s={...initial,...data};
  if(!Array.isArray(s.rows)||!Array.isArray(s.sources))throw Error('Повреждён профиль');
  // Old profiles saved the former opt-out default as true, even on first run.
  const version=data.schema??0;
  if(version<1)s.onStart=false;
  if(version<initial.schema){
    s.sources=withDefaults(s.sources,version);
    s.schema=initial.schema;
  }
  for(const p of s.sources)if(p.status==='Загрузка…')delete p.status;
  return s;
}

export type Group={origin:string;items:ProxyInfo[]};

// Exclusive links are independent of feed order. Shared links contribute to
// the measured availability of every catalog that contains them.
export function sourceStats(groups:Group[],tested:Row[],at:number):SourceStats[]{
  const feeds=groups.map(group=>new Set(group.items.map(p=>p.link)));
  const counts=new Map<string,number>();
  for(const feed of feeds)for(const link of feed)counts.set(link,(counts.get(link)??0)+1);
  const results=new Map(tested.filter(r=>r.checked).map(r=>[r.link,r.ms]));
  return feeds.map(feed=>{
    let unique=0,checked=0,working=0;
    for(const link of feed){
      if(counts.get(link)===1)unique++;
      if(results.has(link)){checked++;if(results.get(link)!==null)working++}
    }
    return {at,found:feed.size,unique,checked,working};
  });
}

export function lastCheck(rows:Row[]){
  // Show the oldest measurement in this selection. A one-row test shouldn't
  // make the entire saved list look fresh.
  return rows.length?rows.reduce((t,r)=>Math.min(t,r.checked),Infinity):0;
}
export function ageLabel(t:number,now:number){
  if(!t)return 'Есть непроверенные';
  const minutes=Math.floor((now-t)/60000);
  if(minutes<1)return 'Только что';
  if(minutes<60)return minutes+' мин назад';
  if(minutes<1440)return Math.floor(minutes/60)+' ч назад';
  return Math.floor(minutes/1440)+' дн. назад';
}
function fresh(p:ProxyInfo,origin:string,now:number,old?:Row):Row{
  return {...p,origin,seen:now,first:old?.first??now,lastGood:old?.lastGood??0,
    history:old?.history??[],name:old?.name??'',favorite:old?.favorite??false,
    manual:old?.manual??false,favoriteOnly:false,checked:0,ms:null,country:''};
}

// Only this scan's catalog entries and explicit user imports belong in the main list.
export function merge(old:Row[],groups:Group[],now:number){
  const byLink=new Map(old.map(r=>[r.link,r]));
  const found=new Map<string,Row>();
  for(const r of old)if(r.manual)found.set(r.link,fresh(r,r.origin,r.seen,r));
  const longest=Math.max(0,...groups.map(g=>g.items.length));
  // Take a turn from each provider so one large publication cannot crowd out the others.
  outer: for(let i=0;i<longest;i++) for(const group of groups){
    if(found.size>=MAX_SCAN)break outer;
    const p=group.items[i]; if(!p||found.has(p.link)) continue;
    found.set(p.link,fresh(p,group.origin,now,byLink.get(p.link)));
  }
  for(const r of old)if(r.favorite&&!found.has(r.link)){
    found.set(r.link,{...r,favoriteOnly:true,ms:null,checked:0});
  }
  return [...found.values()];
}

// An import must not replace the results of a complete scan.
export function addManual(old:Row[],items:ProxyInfo[],now:number){
  const byLink=new Map(old.map(r=>[r.link,r]));
  const added=new Map<string,Row>();
  for(const p of items){
    added.set(p.link,{...fresh(p,'Вручную',now,byLink.get(p.link)),manual:true});
  }
  return [...added.values(),...old.filter(r=>!added.has(r.link))];
}

// Save edits made during a refresh without overwriting the last completed scan.
export function previousWithEdits(previous:Row[],preview:Row[]):Row[]{
  const saved=new Map(previous.map(r=>[r.link,r]));
  for(const row of preview){
    const r=saved.get(row.link);
    if(r){
      if(r.favorite!==row.favorite||r.name!==row.name)
        saved.set(r.link,{...r,favorite:row.favorite,name:row.name});
    }else if(row.favorite)saved.set(row.link,{...row,favoriteOnly:true});
  }
  return [...saved.values()].filter(r=>!r.favoriteOnly||r.favorite);
}
export function record(r:Row,ms:number|null,country:string,now:number){
  r.ms=ms;r.checked=now;if(country)r.country=country;
  r.history=[...r.history.slice(-19),ms!==null];
  if(ms!==null)r.lastGood=now;
}
export function rate(r:Row){return r.history.length?Math.round(100*r.history.filter(Boolean).length/r.history.length):-1}
export function candidates(s:State,rows:Row[]){
  const matches=rows.filter(r=>!r.favoriteOnly&&(!s.protocol||r.kind===s.protocol));
  return s.mode==='recent'?matches.sort((a,b)=>b.first-a.first).slice(0,s.limit):matches.slice(0,MAX_SCAN);
}
export function available(s:State,r:Row){return r.ms!==null && (!s.maximum||r.ms<=s.maximum)}
export function fastest(a:Row,b:Row){return (a.ms??Infinity)-(b.ms??Infinity)}
export function linkFor(r:ProxyInfo,format:string){return format==='tg'?r.link.replace('https://t.me/','tg://'):r.link}
const regions=new Intl.DisplayNames('ru',{type:'region'});
export function region(id:string){return id&&id!=='ZZ'?regions.of(id)||id:'Неизвестно'}
export function when(t:number){
  if(!t)return 'Ещё не проверяли';
  const date=new Date(t);
  return (date.toDateString()===new Date().toDateString()?'':date.toLocaleDateString('ru-RU')+' ')+date.toLocaleTimeString('ru-RU',{hour:'2-digit',minute:'2-digit'});
}

const choices={
  theme:['dark','light','cute'],mode:['best','recent','all','working'],protocol:['','MTProto','SOCKS5'],
  interval:[0,15,30,60,120],parallel:[2,4,6,8,10,12,16],timeout:[2,3,4,6,8,12],
  retries:[0,1,2],limit:[25,50,100,200,500],maximum:[0,100,200,300,500,1000,2000],
  system:[true,false],tray:[true,false],sound:[true,false],onStart:[true,false],updates:[true,false],only:[true,false]
};
type Options=Pick<State,keyof typeof choices>;
export type Backup={
  format:1;created:number;options:Options;sources:Provider[];favorites:{link:string;name:string}[];
};
function invalid():never{throw Error('Файл содержит неподдерживаемые настройки или ссылки.')}
function options(data:Options):Options{
  return Object.fromEntries(Object.entries(choices).map(([field,allowed])=>{
    const value=data[field as keyof Options];
    if(!(allowed as unknown[]).includes(value))invalid();
    return [field,value];
  })) as Options;
}
function uniqueStrings(values:string[]){
  if(new Set(values).size!==values.length)invalid();
}
export function readBackup(data:Backup):Backup{
  if(!data||data.format!==1||!Number.isSafeInteger(data.created)||data.created<=0||data.created>8640000000000000||
    !data.options||!Array.isArray(data.sources)||data.sources.length>MAX_SOURCES||
    !Array.isArray(data.favorites)||data.favorites.length>MAX_SCAN)invalid();
  const list=data.sources.map(p=>{
    if(!p||typeof p.url!=='string'||p.url.length>8192||typeof p.name!=='string'||p.name.length>255||
      !p.name.trim()||typeof p.enabled!=='boolean')invalid();
    const u=new URL(p.url);
    if(u.protocol!=='https:'||u.port||u.username||u.password)invalid();
    return {url:u.href,name:p.name,enabled:p.enabled};
  });
  uniqueStrings(list.map(p=>p.url));
  const favorites=data.favorites.map(p=>{
    if(!p||typeof p.link!=='string'||p.link.length>2400||typeof p.name!=='string'||p.name.length>48)invalid();
    return {link:p.link,name:p.name};
  });
  uniqueStrings(favorites.map(p=>p.link));
  return {format:1,created:data.created,options:options(data.options),sources:list,favorites};
}

export function makeBackup(s:State,created:number):Backup{
  return readBackup({format:1,created,options:s,sources:s.sources,favorites:s.rows.filter(r=>r.favorite)});
}

export function restoreBackup(s:State,file:Backup,parsed:ProxyInfo[],now:number):State{
  if(parsed.length!==file.favorites.length)invalid();
  const rows=new Map(s.rows.map(r=>[r.link,r]));
  file.favorites.forEach(({link,name},i)=>{
    if(parsed[i]?.link!==link)invalid();
    const current=rows.get(link);
    const row=current??{...fresh(parsed[i],'Резервная копия',now),favoriteOnly:true};
    rows.set(link,{...row,favorite:true,name:row.name||name});
  });
  return {...s,...file.options,sources:file.sources,rows:[...rows.values()]};
}
