import test from 'node:test';
import assert from 'node:assert/strict';
import { defaults, merge, record, rate, candidates, available, fastest } from '../src/model.ts';
const make=n=>({host:n+'.example',port:443,kind:'SOCKS5',link:'https://t.me/socks?server='+n+'.example&port=443'});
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
