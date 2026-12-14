import sources from './sources.json' with {type:'json'};
export type ProxyInfo={link:string;host:string;port:number;kind:'MTProto'|'SOCKS5'};
export type Row=ProxyInfo & {
  origin:string;first:number;seen:number;checked:number;lastGood:number;
  ms:number|null;country:string;history:boolean[];favorite:boolean;name:string;manual:boolean;
};
export type Provider={url:string;name:string;enabled:boolean;status?:string;count?:number};
export type State={
  theme:'dark'|'light'|'cute';system:boolean;tray:boolean;sound:boolean;
  onStart:boolean;updates:boolean;interval:number;parallel:number;timeout:number;
  retries:number;limit:number;maximum:number;protocol:string;mode:'best'|'recent'|'all'|'working';
  sources:Provider[];rows:Row[];refreshed:number;only:boolean;
};
export function defaults():State{
  return {theme:'dark',system:false,tray:false,sound:false,onStart:true,updates:true,
    interval:0,parallel:10,timeout:4,retries:0,limit:100,maximum:0,protocol:'',
    mode:'best',sources:structuredClone(sources),rows:[],refreshed:0,only:true};
}
export function merge(old:Row[],groups:{origin:string;items:ProxyInfo[];manual?:boolean}[],now:number){
  const byLink=new Map(old.map(r=>[r.link,r]));
  const found=new Map<string,Row>();
  const longest=Math.max(0,...groups.map(g=>g.items.length));
  // Take a turn from each provider so one large publication cannot crowd out the others.
  for(let i=0;i<longest;i++) for(const group of groups){
    const p=group.items[i]; if(!p||found.has(p.link)) continue;
    const r=byLink.get(p.link) || {...p,first:now,checked:0,lastGood:0,ms:null,country:'',history:[],favorite:false,name:'',manual:false,origin:group.origin,seen:now};
    r.seen=now;
    if(group.manual)r.manual=true;
    if(!r.manual)r.origin=group.origin;
    if(found.size<4000)found.set(p.link,r);
  }
  const retained=old.filter(r=>!found.has(r.link)&&(r.favorite||r.manual||r.lastGood>now-7*86400000));
  return [...retained.filter(r=>r.manual),...found.values(),...retained.filter(r=>!r.manual)];
}
export function record(r:Row,ms:number|null,country:string,now:number){
  r.ms=ms;r.checked=now;if(country)r.country=country;
  r.history=[...r.history.slice(-19),ms!==null];
  if(ms!==null)r.lastGood=now;
}
export function rate(r:Row){return r.history.length?Math.round(100*r.history.filter(Boolean).length/r.history.length):-1}
export function candidates(s:State,rows:Row[]){
  const matches=rows.filter(r=>!s.protocol||r.kind===s.protocol);
  return s.mode==='recent'?matches.sort((a,b)=>b.first-a.first).slice(0,s.limit):matches.slice(0,4000);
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
