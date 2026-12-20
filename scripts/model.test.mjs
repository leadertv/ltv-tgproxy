import test from 'node:test';
import assert from 'node:assert/strict';
import { defaults, merge, record, rate, candidates, available, fastest, loadProfile, addManual, previousWithEdits, MAX_SOURCES, withDefaults } from '../src/model.ts';
import { sourceStats, lastCheck, ageLabel, makeBackup, readBackup, restoreBackup } from '../src/model.ts';
const make=n=>({host:n+'.example',port:443,kind:'SOCKS5',link:'https://t.me/socks?server='+n+'.example&port=443'});
test('per-feed stats count overlapping links once and exclude untested links',()=>{
  const feeds=[{origin:'a',items:[make(1),make(1),make(2)]},{origin:'b',items:[make(2),make(3),make(4)]}];
  const rows=merge([],feeds,100);
  for(const row of rows)if(row.host!=='4.example')record(row,row.host==='1.example'?null:21,'DE',120);
  const expected=[
    {found:2,unique:1,checked:2,working:1,at:200},
    {found:3,unique:2,checked:2,working:2,at:200}
  ];
  assert.deepEqual(sourceStats(feeds,rows,200),expected);
  assert.deepEqual(sourceStats(feeds.reverse(),rows,200),expected.reverse());
});
test('age refers to the oldest measurement in the selection',()=>{
  const rows=merge([],[{origin:'a',items:[make(1),make(2)]}],100);
  assert.equal(lastCheck(rows),0);
  record(rows[0],110,'DE',1000);record(rows[1],200,'PL',81000);
  assert.equal(lastCheck(rows),1000);
  assert.equal(ageLabel(lastCheck(rows),121000),'2 мин назад');
  assert.equal(ageLabel(1000,3601000),'1 ч назад');
  assert.equal(ageLabel(1000,86401000),'1 дн. назад');
});
test('backup only transfers options, sources, and named favorites; restore merges without stale pings',()=>{
  const s=defaults();
  s.theme='cute';s.sources[0].status='Ошибка';s.sources[1].enabled=false;
  s.rows=merge([],[{origin:'feed',items:[make(1),make(2),make(3)]}],100);
  s.rows[0].favorite=s.rows[1].favorite=true;
  s.rows[0].name='Пример';s.rows[1].name='Имя из копии';
  record(s.rows[0],123,'DE',200);
  const serialized=JSON.stringify(makeBackup(s,300));
  for(const field of ['3.example','history','checked','ms":123','Ошибка'])assert.ok(!serialized.includes(field));
  const backup=readBackup(JSON.parse(serialized));
  const local=defaults();
  local.rows=merge([],[{origin:'here',items:[make(2),make(4)]}],120);
  local.rows[0].name='Моё имя';local.rows[1].favorite=true;
  record(local.rows[0],50,'PL',200);
  const result=restoreBackup(local,backup,[make(1),make(2)],310);
  assert.equal(result.theme,'cute');
  assert.equal(result.sources[1].enabled,false);
  assert.equal(result.rows.filter(r=>r.favorite).length,3);
  assert.equal(result.rows[0].name,'Моё имя');assert.equal(result.rows[0].ms,50);
  assert.equal(result.rows[2].name,'Пример');assert.equal(result.rows[2].ms,null);
  assert.deepEqual(candidates(result,result.rows).map(r=>r.host),['2.example','4.example']);
  assert.equal(local.rows[0].favorite,false);
});
test('invalid backups cannot change the active profile',()=>{
  const saved=makeBackup(defaults(),200);
  assert.throws(()=>readBackup({...saved,format:2}));
  assert.throws(()=>readBackup({...saved,options:{...saved.options,parallel:999999}}));
  assert.throws(()=>readBackup({...saved,sources:[{url:'file:///private',name:'file',enabled:true}]}));
  assert.throws(()=>readBackup({...saved,sources:[...saved.sources,saved.sources[0]]}));
  assert.throws(()=>restoreBackup(defaults(),saved,[make(1)],220));
});
test('preserves saved proxies across feed changes and deduplicates entries',()=>{
  let records=merge([], [{origin:'a',items:[make(1),make(2),make(2)]}],1000000000);
  assert.equal(records.length,2);
  records[0].favorite=true;records[0].name='Home';
  records=merge(records,[{origin:'b',items:[make(2),make(3)]}],2000000000);
  assert.equal(records.find(r=>r.favorite).name,'Home');
  assert.equal(records[0].first,1000000000);
  assert.equal(candidates({...defaults(),mode:'recent',limit:1},records)[0].host,'3.example');
});
test('orders by milliseconds and computes success over a sliding window',()=>{
  const rows=merge([], [{origin:'x',items:[make(1),make(2),make(3)]}],500);
  for(let i=0;i<30;i++)record(rows[0],230,'FR',i+1);
  record(rows[0],null,'FR',42);
  record(rows[1],325,'PL',43);record(rows[2],95,'DE',44);
  assert.equal(rows[0].lastGood,30);assert.equal(rate(rows[0]),95);
  assert.deepEqual(rows.sort(fastest).map(r=>r.ms),[95,325,null]);
  assert.equal(rows.filter(r=>available({...defaults(),maximum:300},r)).length,1);
});

test('startup restores the last scan without opting old or new users into automatic scanning',()=>{
  const now=defaults();
  assert.equal(now.onStart,false);
  assert.equal(now.interval,0);
  const rows=merge([], [{origin:'a',items:[make(1)]}],100);
  record(rows[0],14,'DE',120);
  const saved={rows,refreshed:120,onStart:true,updates:true,theme:'cute'};
  const restored=loadProfile(JSON.parse(JSON.stringify(saved)));
  assert.equal(restored.onStart,false);
  assert.equal(restored.updates,true);
  assert.equal(restored.refreshed,120);
  assert.equal(restored.theme,'cute');
  assert.deepEqual(restored.rows,rows);
  restored.onStart=true;
  assert.equal(loadProfile(restored).onStart,true);
});

test('new catalogs are added once without re-enabling or reinstating removed sources',()=>{
  const list=defaults().sources;
  const own={name:'Own',url:'https://example.org/list',enabled:true};
  const state=loadProfile({sources:[own,{...list[0],enabled:false},{...list[4],enabled:false}]});
  assert.deepEqual(state.sources.map(p=>p.url),[own.url,list[0].url,...list.slice(4).map(p=>p.url)]);
  assert.equal(state.sources[1].enabled,false);
  assert.equal(state.sources[2].enabled,false);
  state.sources.pop();
  assert.deepEqual(loadProfile(state).sources,state.sources);
  assert.equal(withDefaults(state.sources).length,list.length+1);
  assert.equal(withDefaults(Array.from({length:MAX_SOURCES-1},(_,i)=>({...own,url:own.url+i}))).length,MAX_SOURCES);
});

test('full scan drops even recently working links and never reuses a positive ping',()=>{
  const before=merge([], [{origin:'old',items:[make(1),make(2),make(3)]}],100);
  for(const row of before)record(row,35,'DE',105);
  before[0].favorite=true;
  before[2].name='Custom';
  const after=merge(before,[{origin:'new',items:[make(3),make(4)]}],110);
  assert.deepEqual(candidates(defaults(),after).map(r=>r.host),['3.example','4.example']);
  assert.equal(after.filter(r=>available(defaults(),r)).length,0);
  assert.equal(after.some(r=>r.host==='2.example'),false);
  assert.equal(after[0].checked,0);
  assert.equal(after[0].lastGood,105);
  assert.equal(after[0].name,'Custom');
  assert.deepEqual(after[0].history,[true]);
  const archived=after.find(r=>r.favorite);
  assert.equal(archived.favoriteOnly,true);
  record(archived,12,'US',114);
  assert.ok(!candidates(defaults(),after).includes(archived));
  assert.equal(merge(after,[{origin:'new',items:[make(1)]}],115)[0].favoriteOnly,false);
});

test('manual imports preserve the main list and the next scan rechecks them once',()=>{
  const initial=merge([], [{origin:'feed',items:[make(1),make(2)]}],100);
  record(initial[0],30,'CH',102);
  const imported=addManual(initial,[make(2),make(3),make(3)],500);
  assert.equal(imported.length,3);
  assert.equal(imported.find(r=>!r.manual).ms,30);
  record(imported[0],10,'US',510);
  const next=merge(imported,[{origin:'feed',items:[make(2),make(4)]}],520);
  assert.deepEqual(next.map(r=>r.host),['2.example','3.example','4.example']);
  assert.deepEqual(next.map(r=>r.ms),[null,null,null]);
  assert.equal(next.filter(r=>r.manual).length,2);
});

test('saving or cancelling a partial scan keeps the previous results and new favorites',()=>{
  const last=merge([], [{origin:'old',items:[make(1),make(2)]}],100);
  record(last[0],10,'DE',110);
  last[1].favorite=true;
  const current=merge(last,[{origin:'feed',items:[make(1),make(3)]}],120);
  record(current[0],null,'US',125);
  current[0].name='Name';
  current[1].favorite=true;
  current[2].favorite=false;
  const saved=previousWithEdits(last,current);
  assert.deepEqual(candidates(defaults(),saved).map(r=>r.host),['1.example','2.example']);
  assert.equal(saved[0].ms,10);
  assert.equal(saved[0].name,'Name');
  assert.deepEqual(saved[0].history,[true]);
  assert.deepEqual(saved.filter(r=>r.favorite).map(r=>r.host),['3.example']);
  assert.equal(last[1].favorite,true);
});
