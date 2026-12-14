<script lang="ts">
  import {onMount,tick} from 'svelte';
  import {invoke} from '@tauri-apps/api/core';
  import {listen} from '@tauri-apps/api/event';
  import QRCode from 'qrcode';
  import {ArrowUpRight,Heart,CloudDownload,Moon,Sun,Settings,Minus,Square,X,Copy,
    Star,Check,Plus,RefreshCw,Search,Globe,Send,QrCode,Download,Trash2,ArrowUp,ArrowDown,
    Activity,Server,Wifi,Database,SlidersHorizontal,Upload,ChevronRight,
    Info,Clock3,HeartHandshake,ExternalLink,ArrowRight,RotateCcw} from '@lucide/svelte';
  import Status from './Status.svelte';
  import {defaults,merge,record,rate,candidates,fastest,available,region,when,linkFor,type ProxyInfo,type Row,type Provider} from './model';
  import {win,native,mobile,persist,restore,readList,saveFile} from './bridge';
  import {version} from '../package.json';
  const card=(import.meta.env.VITE_DONATION_CARD||'0000000000000000').replace(/\D/g,'');
  const flags=import.meta.glob('/node_modules/flag-icons/flags/4x3/*.svg',{eager:true,query:'?url',import:'default'}) as Record<string,string>;
  const flag=(id:string)=>flags['/node_modules/flag-icons/flags/4x3/'+id.toLowerCase()+'.svg'];
  const themes={dark:{name:'Тёмная',icon:Moon},light:{name:'Светлая',icon:Sun},cute:{name:'Няшная',icon:Heart}};
  const tabs=['Основные','Проверка','Источники','О программе'];
  let s=defaults(),ready=false,maximized=false,favs=false,modal='',tab=0;
  let dialog:HTMLDialogElement,current:Row,filter='',place='',sort='ping',desc=false;
  let toast='',warning='',input='',srcInput='',srcName='',draft='',format='https',qr='',qrData='';
  let running=false,fetching=false,run=0,done=0,total=0,stopped=false,started=0,visible=100;
  let upgrade='',updateText='',installing=false,looking=false,testing=false;
  let notice:ReturnType<typeof setTimeout>,lastAuto=0;
  let pending=new Map<string,Row>();
  $: theme=themes[s.theme];
  $: document.documentElement.dataset.theme=s.theme;
  $: custom=win&&!s.system;
  $: favorites=s.rows.filter(r=>r.favorite);
  $: base=favs?favorites:candidates(s,s.rows);
  $: matching=base.filter(r=>(!place||r.country===place)&&(!filter||[r.name,r.host+':'+r.port,r.kind,region(r.country),r.origin].join(' ').toLowerCase().includes(filter.toLowerCase().trim())));
  $: live=matching.filter(r=>available(s,r)).sort(fastest);
  $: best=live[0];
  $: locations=[...new Set(base.map(r=>r.country).filter(c=>c&&c!=='ZZ'))].sort((a,b)=>region(a).localeCompare(region(b)));
  $: selected=favs?matching:((s.only||s.mode==='working')?live:matching);
  $: scoped=!favs&&s.mode==='best'?[...selected].sort(fastest).slice(0,s.limit):selected;
  $: rows=[...scoped].sort((a,b)=>{
    const x=sort==='ping'?fastest(a,b):sort==='country'?region(a.country).localeCompare(region(b.country)):sort==='server'?a.host.localeCompare(b.host):sort==='stability'?rate(b)-rate(a):b.first-a.first;
    return desc?-x:x;
  });
  $: if(modal==='qr'&&current)renderQR(linkFor(current,format));
  function tell(v:unknown){toast=String(v);clearTimeout(notice);notice=setTimeout(()=>toast='',3800)}
  function write(){if(ready)return persist(s).catch(()=>{warning='Не удалось сохранить данные на устройстве.'})}
  function page(f:boolean){favs=f;place='';filter='';visible=100}
  function order(k:string){desc=sort===k?!desc:false;sort=k}
  function open(which:string){modal=which;if(!dialog.open)dialog.showModal();dialog.scrollTop=0;tick().then(()=>dialog.querySelector<HTMLButtonElement>('.close')?.focus())}
  function settings(n=0){tab=n;open('settings')}
  function close(){if(installing)return;dialog.close();modal='';write()}
  function cycle(){s.theme=s.theme==='dark'?'light':s.theme==='light'?'cute':'dark';win?.setTheme(s.theme==='dark'?'dark':'light').catch(tell);write()}
  async function frame(enabled:boolean){
    if(!win)return;
    try{await win.setDecorations(enabled);s.system=enabled;write()}catch{tell('Не удалось изменить рамку окна')}
  }
  async function exit(){
    if(installing)return;
    await write();if(s.tray)await win?.hide();else await win?.destroy()
  }
  async function go(target:string){try{await invoke('external',{target})}catch(e){tell(e)}}
  async function copy(value:string){
    try{await navigator.clipboard.writeText(value);tell('Скопировано')}catch{tell('Нет доступа к буферу обмена')}
  }
  function star(r:Row){r.favorite=!r.favorite;s.rows=s.rows;write()}
  function edit(r:Row){current=r;draft=r.name;open('details')}
  function changeName(){current.name=draft.trim();s.rows=s.rows;close()}
  function removeManual(){s.rows=s.rows.filter(r=>r!==current);close()}
  function showQR(r:Row){current=r;qr='';format='https';open('qr')}
  async function renderQR(link:string){
    qrData=link;
    try{const img=await QRCode.toDataURL(link,{width:800,margin:4,errorCorrectionLevel:'M'});if(qrData===link)qr=img}catch{tell('Не удалось создать QR-код')}
  }
  async function saveQR(){
    try{if(await saveFile('LTV-TGProxy.png',Uint8Array.from(atob(qr.split(',')[1]),c=>c.charCodeAt(0))))tell('QR-код сохранён')}catch(e){tell(e)}
  }
  async function exportList(){
    try{if(await saveFile('LTV-TGProxy.txt',favorites.map(r=>r.link).join('\n')))tell('Ссылки сохранены')}catch(e){tell(e)}
  }
  async function loadFile(){try{const file=await readList();if(file)input=file}catch(e){tell(e)}}
  async function add(){
    try{
      const items=await invoke<ProxyInfo[]>('parse_text',{text:input});
      s.rows=merge(s.rows,[{origin:'Вручную',items,manual:true}],Date.now());
      const links=new Set(items.map(p=>p.link));
      const added=s.rows.filter(r=>links.has(r.link));
      if(favs){added.forEach(r=>r.favorite=true);s.rows=s.rows}
      input='';close();tell('Принято ссылок · '+items.length);await start(added);
    }catch(e){tell(e)}
  }
  function addSource(){
    try{
      const u=new URL(srcInput.trim());
      if(u.protocol!=='https:'||u.port||u.username||u.password)throw Error();
      if(u.hostname==='t.me'&&/^\/[\w]+\/?$/.test(u.pathname))u.pathname='/s'+u.pathname;
      if(u.hostname==='github.com'&&u.pathname.includes('/blob/')){u.hostname='raw.githubusercontent.com';u.pathname=u.pathname.replace('/blob/','/')}
      if(s.sources.some(p=>p.url===u.href))return tell('Источник уже добавлен');
      if(s.sources.length>=24)return tell('Лимит источников · 24');
      s.sources=[{name:srcName.trim()||u.hostname,url:u.href,enabled:true},...s.sources];srcInput='';srcName='';write();
    }catch{tell('Введи адрес источника с https://')}
  }
  async function download(p:Provider){
    p.status='Загрузка…';s.sources=s.sources;
    try{
      const items=await invoke<ProxyInfo[]>('source',{url:p.url});
      p.count=items.length;p.status='';return {items,origin:p.name}
    }catch(e){p.status=String(e);return {items:[] as ProxyInfo[],origin:p.name}}
    finally{s.sources=s.sources}
  }
  async function providers(list:Provider[]){
    testing=true;
    const groups=[];
    try{for(let i=0;i<list.length&&!stopped;i+=4)groups.push(...await Promise.all(list.slice(i,i+4).map(download)))}
    finally{testing=false;write()}
    return groups;
  }
  async function trySources(list:Provider[]){stopped=false;await providers(list)}
  async function stop(){
    stopped=true;
    if(!fetching)await invoke('cancel').catch(tell);
  }
  function result([id,r]:[number,{link:string;ms:number|null;country:string}]){
    const row=pending.get(r.link);if(id!==run||!row)return;
    pending.delete(r.link);
    record(row,r.ms,r.country,Date.now());done++;s.rows=s.rows;
    if(done%60===0)write()
  }
  async function measure(list:Row[]){
    pending=new Map(list.map(r=>[r.link,r]));run++;
    await invoke('scan',{run,links:[...pending.keys()],parallel:s.parallel,seconds:s.timeout,retries:s.retries});
    await tick()
  }
  async function start(subset?:Row[]){
    if(running||testing||!ready||!native)return;
    running=true;stopped=false;done=0;total=0;warning='';started=Date.now();lastAuto=started;
    try{
      let list=subset;
      if(!list&&!favs){
        fetching=true;
        const groups=await providers(s.sources.filter(p=>p.enabled));
        if(stopped)return;
        if(groups.some(g=>g.items.length)){
          s.rows=merge(s.rows,groups,started);s.refreshed=started;
        }else warning=s.rows.length?'Источники недоступны. Проверяю сохранённые прокси.':'Нет данных. Проверь источники или добавь ссылки вручную.';
        list=candidates(s,s.rows);
      }
      fetching=false;
      list=(list||favorites).slice(0,4000);
      if(!list.length){if(!warning)tell('Нет конфигураций для проверки');return}
      total=list.length;
      await measure(list);
      if(!stopped&&!subset&&!favs){
        const top=list.filter(r=>r.checked>=started&&available(s,r)).sort(fastest).slice(0,5);
        if(top.length){total+=top.length;await measure(top)}
      }
      if(!stopped&&s.sound){const ctx=new AudioContext(),osc=ctx.createOscillator(),gain=ctx.createGain();gain.gain.value=.045;osc.connect(gain);gain.connect(ctx.destination);osc.start();osc.stop(ctx.currentTime+.14);osc.onended=()=>ctx.close()}
    }catch(e){tell(e)}finally{
      running=false;fetching=false;pending.clear();lastAuto=Date.now();write()
    }
  }
  async function checkUpdates(){
    if(looking||installing)return;
    looking=true;updateText='Связываюсь с GitHub…';
    try{upgrade=await invoke<string|null>('check_update')||'';updateText=upgrade?'Доступна версия '+upgrade:'Установлена последняя версия'}
    catch(e){updateText=String(e)}finally{looking=false}
  }
  async function install(){
    if(installing||running||!upgrade)return;
    installing=true;updateText='Загрузка с GitHub…';
    try{await write();await invoke('install_update',{expected:upgrade});if(mobile)updateText='Выбери APK на странице релиза'}
    catch(e){updateText=String(e)}finally{installing=false}
  }
  onMount(()=>{
    const off:(()=>void)[]=[];
    (async()=>{
      try{
        s=await restore();
        if(native){
          off.push(await listen<[number,{link:string;ms:number|null;country:string}]>('checked',e=>result(e.payload)));
          off.push(await listen<number>('download',e=>updateText='Загрузка · '+e.payload+'%'));
          off.push(await listen<[number,number]>('update-retry',({payload:[n,total]})=>{
            if(installing||looking)updateText=`Повторное подключение к GitHub · попытка ${n} из ${total}`;
          }));
          if(win){
            if(s.system)await frame(true);
            await win.setTheme(s.theme==='dark'?'dark':'light');
            off.push(await win.onResized(async()=>{maximized=await win!.isMaximized()}));
            off.push(await win.onCloseRequested(e=>{e.preventDefault();exit()}));
          }
        }
        ready=true;lastAuto=Date.now();
        if(native&&s.updates)checkUpdates();
        if(native&&s.onStart)start();
      }catch(e){warning='Ошибка запуска · '+String(e)}
    })();
    const timer=setInterval(()=>{if(!running&&s.interval&&Date.now()-lastAuto>=s.interval*60000&&!favs&&!modal)start()},15000);
    return ()=>{clearInterval(timer);off.forEach(f=>f())}
  });
</script>
<header class:custom data-tauri-drag-region={custom?'deep':undefined}>
  <div class="head">
    <button class="brand" title="Открыть leadertv.ru" on:click={()=>go('site')}>
      <span class="brand-mark" aria-hidden="true">
        <svg viewBox="0 0 40 36" width="36" height="32">
          <path fill="currentColor" d="M3 5h20l13 11.2a2.3 2.3 0 0 1 0 3.6L23 31H3l6-9h9l-3.5 5L28 18 14.5 9l3.5 5H9z"/>
        </svg>
      </span>
      <span>LTV <em>TGProxy</em></span>
    </button>
    <nav>
      <button class:current={!favs} on:click={()=>page(false)}>Прокси</button>
      <button class:current={favs} on:click={()=>page(true)}>Избранное {#if favorites.length}<small>{favorites.length}</small>{/if}</button>
    </nav>
    <div class="spacer"></div>
    <button class="site" on:click={()=>go('site')}>Наш сайт <ArrowUpRight size={15}/></button>
    <button class="soft support" aria-label="Поддержать" title="Поддержать" on:click={()=>open('support')}><Heart size={17}/><span>Поддержать</span></button>
    <div class="preferences">
      <button class="icon cloud" title="Релизы на GitHub" aria-label="Релизы на GitHub" on:click={()=>go('release')}><CloudDownload size={19}/></button>
      <button class="icon theme" title={'Сменить тему · '+theme.name} aria-label="Сменить тему" on:click={cycle}><svelte:component this={theme.icon} size={19}/></button>
      <button class="icon settings" class:available={upgrade} title="Настройки" aria-label="Настройки" on:click={()=>settings()}><Settings size={19}/></button>
    </div>
    {#if custom}
      <div class="window-buttons">
        <button title="Свернуть" aria-label="Свернуть" on:click={()=>s.tray?win?.hide():win?.minimize()}><Minus size={17}/></button>
        <button title="Развернуть или восстановить" aria-label="Развернуть или восстановить" on:click={()=>win?.toggleMaximize()}>{#if maximized}<Copy size={15}/>{:else}<Square size={15}/>{/if}</button>
        <button class="quit" title="Закрыть" aria-label="Закрыть" on:click={exit}><X size={18}/></button>
      </div>
    {/if}
  </div>
</header>
<div class="content">
<main class="wrap">
  <div class="hero row">
    <div>
      {#if favs}<h1>Избранные <em>прокси</em></h1><p>Сохраняются даже после обновления списка.</p>
      {:else}<h1>Прокси <em>Telegram</em></h1><p>Опять ничего не работает? Сейчас посмотрим.</p>{/if}
    </div>
    <div class="row commands">
      {#if running}
        <button class="soft" on:click={stop} disabled={stopped}><Square size={14} fill="currentColor"/>{stopped?'Остановка…':'Остановить'}</button>
      {:else}
        <button class="soft" on:click={()=>start()} disabled={testing||!ready||(favs&&!favorites.length)}><RefreshCw size={16}/>{favs?'Проверить все':'Обновить список'}</button>
      {/if}
      <button class="primary" disabled={!best} title="Открыть самый быстрый прокси в Telegram" on:click={()=>go(best.link)}><Send size={17}/>Подключиться к лучшему</button>
    </div>
  </div>
  <div class="stats">
    <div><i><Server/></i><div><small>{favs?'Сохранено':'Найдено'}</small><strong>{base.length.toLocaleString('ru-RU')}</strong></div></div>
    <div><i class="ok"><Wifi/></i><div><small>Доступно</small><strong>{live.length}</strong></div></div>
    <div><i><Activity/></i><div><small>Лучший пинг</small><strong>{best?.ms??'—'} <small>мс</small></strong></div></div>
    <button on:click={()=>page(true)}><i class="gold"><Star/></i><div><small>В избранном</small><strong>{favorites.length}</strong></div></button>
  </div>
  {#if warning}<div class="warn">{warning} <button on:click={()=>settings(2)}>Источники <ChevronRight size={14}/></button></div>{/if}
  <div class="bar row">
    <h2>{favs?'Избранное':'Список прокси'} <small>{rows.length}</small></h2>
    <div class="spacer"></div>
    {#if running}
      <span class="progress"><RefreshCw class="spin" size={14}/>{fetching?'Сбор ссылок…':'Проверено '+done+' из '+total}</span>
    {:else if !favs}
      <button class="source" on:click={()=>settings(2)}><Database size={15}/>Источники · {s.sources.filter(p=>p.enabled).length}</button>
    {:else}
      <button class="source" disabled={!favorites.length} on:click={exportList}><Download size={16}/>Экспорт</button>
      <button class="source" disabled={!favorites.length} on:click={()=>open('clear')}><Trash2 size={16}/>Очистить</button>
    {/if}
    <button class="soft add" disabled={running||testing} on:click={()=>open('add')}><Plus size={16}/>{favs?'Импорт':'Добавить'}</button>
  </div>
  <div class="panel">
    {#if running}<div class="track"><div style:width={fetching?'18%':(100*done/Math.max(1,total))+'%'}></div></div>{/if}
    <div class="filters row">
      <label class="field search"><Search size={17}/><input aria-label="Поиск прокси" placeholder="Поиск по серверу, стране или источнику" bind:value={filter}/>{#if filter}<button aria-label="Сбросить поиск" on:click={()=>filter=''}><X size={15}/></button>{/if}</label>
      <label class="field countries"><Globe size={16}/><select aria-label="Страна" bind:value={place}><option value="">Все страны</option>{#each locations as id}<option value={id}>{region(id)}</option>{/each}</select></label>
      {#if !favs}<label class="toggle" title="Скрыть прокси без ответа"><input type="checkbox" disabled={s.mode==='working'} checked={s.only||s.mode==='working'} on:change={()=>{s.only=!s.only;write()}}/>Только рабочие</label>{/if}
      <button class="icon tune" title="Настроить проверку" aria-label="Настроить проверку" on:click={()=>settings(1)}><SlidersHorizontal size={17}/></button>
    </div>
    <div class="grid heading">
      <span></span>
      {#each [['country','Страна'],['server','Сервер'],['ping','Пинг'],['stability','Стабильность']] as col}
        <button class:active={sort===col[0]} on:click={()=>order(col[0])}>{col[1]}{#if sort===col[0]}{#if desc===(col[0]==='stability')}<ArrowUp size={14}/>{:else}<ArrowDown size={14}/>{/if}{/if}</button>
      {/each}
      <span>Действия</span>
    </div>
    {#each rows.slice(0,visible) as r (r.link)}
      <div class="grid entry">
        <button class="icon star" class:gold={r.favorite} on:click={()=>star(r)} title={r.favorite?'Убрать из избранного':'В избранное'} aria-label="Избранное" aria-pressed={r.favorite}><Star size={18} fill={r.favorite?'currentColor':'none'}/></button>
        <div class="country">{#if flag(r.country)}<img src={flag(r.country)} alt=""/>{:else}<Globe size={18}/>{/if}<span>{region(r.country)}</span></div>
        <button class="host" on:click={()=>edit(r)} title={'Сведения · '+r.host+':'+r.port}><b>{r.name||r.host+':'+r.port}</b><small>{r.kind} <span>·</span> {r.name?r.host+':'+r.port:r.origin}</small></button>
        <div class="latency"><Status ms={r.ms} checked={r.checked} busy={running&&pending.has(r.link)}/></div>
        <button class="stability" title="История проверок" on:click={()=>edit(r)}>
          <span>{rate(r)<0?'—':rate(r)+'%'}</span>
          <span class="bars">{#each Array(10) as _,i}<i class:success={r.history.slice(-10)[i]===true} class:fail={r.history.slice(-10)[i]===false}></i>{/each}</span>
        </button>
        <div class="actions">
          <button class="connect" title="Открыть в Telegram" on:click={()=>go(r.link)}><Send size={15}/>Telegram</button>
          <button class="icon" title="Скопировать ссылку" aria-label="Скопировать ссылку" on:click={()=>copy(r.link)}><Copy size={16}/></button>
          <button class="icon" title="Показать QR-код" aria-label="Показать QR-код" on:click={()=>showQR(r)}><QrCode size={18}/></button>
          <button class="icon" title="Проверить ещё раз" aria-label="Проверить ещё раз" disabled={running||testing} on:click={()=>start([r])}><RefreshCw size={15}/></button>
        </div>
      </div>
    {:else}
      <div class="empty">
        {#if running}<Activity size={33}/><strong>{fetching?'Загружаю списки':'Жду ответа Telegram'}</strong><p>Доступные прокси появятся здесь по мере проверки.</p>
        {:else if favs&&!favorites.length}<Star size={32}/><strong>В избранном пока пусто</strong><p>Нажми на звезду рядом с прокси, чтобы сохранить его.</p><button on:click={()=>page(false)}>К списку прокси <ArrowRight size={15}/></button>
        {:else if filter||place}<Search size={32}/><strong>Совпадений нет</strong><button on:click={()=>{filter='';place=''}}>Сбросить поиск и страну</button>
        {:else}<Server size={32}/><strong>{base.length?'Доступных прокси пока нет':'Список пока пуст'}</strong><p>{base.length?'Попробуй повторить проверку или изменить фильтры.':'Обнови список из открытых источников или добавь свои ссылки.'}</p><button on:click={()=>settings(2)}>Настроить источники <ArrowRight size={15}/></button>{/if}
      </div>
    {/each}
    {#if rows.length>visible}<button class="more" on:click={()=>visible+=80}>Показать ещё {Math.min(80,rows.length-visible)}</button>{/if}
  </div>
  <div class="caption"><Info size={14}/> При проверке владелец прокси видит твой IP. Используй источники, которым доверяешь.</div>
</main>
<footer class="wrap"><button on:click={()=>settings(3)}>LTV TGProxy v{version}</button><span class="spacer"></span>
  {#if s.refreshed}<span><Clock3 size={13}/> Список обновлён в {when(s.refreshed)}</span>{/if}
  <button on:click={()=>go('site')}><Globe size={14}/> leadertv.ru</button></footer>
</div>
<dialog bind:this={dialog} class:wide={modal==='settings'} on:cancel|preventDefault={close} aria-label="LTV TGProxy">
  <button class="icon close" title="Закрыть" aria-label="Закрыть" disabled={installing} on:click={close}><X size={20}/></button>
  {#if modal==='settings'}
    <h2>Настройки</h2>
    <div class="tabs">{#each tabs as t,i}<button class:chosen={tab===i} on:click={()=>tab=i}>{t}</button>{/each}</div>
    {#if tab===0}
      <label class="setting">Оформление<button class="soft" on:click={cycle}><svelte:component this={theme.icon} size={16}/>{theme.name}</button></label>
      {#if win}
        <label class="toggle setting"><span>Стандартная рамка Windows<small>Системный заголовок и кнопки окна</small></span><input type="checkbox" checked={s.system} on:change={()=>frame(!s.system)}/></label>
        <label class="toggle setting"><span>Сворачивать в трей<small>Закрытие окна тоже скроет его в трее</small></span><input type="checkbox" bind:checked={s.tray}/></label>
      {/if}
      <label class="toggle setting">Обновлять список при запуске<input type="checkbox" bind:checked={s.onStart}/></label>
      <label class="setting">Автообновление списка<select bind:value={s.interval}><option value={0}>Выключено</option>{#each [15,30,60,120] as n}<option value={n}>{n} мин</option>{/each}</select></label>
      <label class="toggle setting">Звук по окончании проверки<input type="checkbox" bind:checked={s.sound}/></label>
      <label class="toggle setting">Искать новые версии на GitHub при запуске<input type="checkbox" bind:checked={s.updates}/></label>
      <div class="row version">
        <div>
          <b>LTV TGProxy v{version}</b>
          <small role="status">{updateText||'Обновления из GitHub Releases'}</small>
          {#if upgrade&&running}<small>Для обновления останови проверку прокси или дождись её окончания.</small>{/if}
        </div>
        {#if upgrade}<button class="primary" disabled={running||installing} on:click={install}><Download size={16}/><span>{mobile?'Скачать APK':'Обновить и перезапустить'}</span></button>
        {:else}<button class="soft" disabled={looking} on:click={checkUpdates}><RefreshCw size={15}/><span>Проверить обновления</span></button>{/if}
      </div>
    {:else if tab===1}
      <label class="setting">Показывать<select bind:value={s.mode} on:change={e=>{s.only=e.currentTarget.value!=='all';place=''}}><option value="best">Лучшие</option><option value="recent">Последние найденные</option><option value="working">Все рабочие</option><option value="all">Все найденные</option></select></label>
      <label class="setting">Количество результатов<select disabled={['all','working'].includes(s.mode)} bind:value={s.limit}>{#each [25,50,100,200,500] as n}<option value={n}>{n}</option>{/each}</select></label>
      <label class="setting">Тип прокси<select bind:value={s.protocol}><option value="">Все типы</option><option>MTProto</option><option>SOCKS5</option></select></label>
      <label class="setting">Параллельные проверки<select bind:value={s.parallel}>{#each [2,4,6,8,10,12,16] as n}<option value={n}>{n}</option>{/each}</select></label>
      <label class="setting">Ожидание ответа<select bind:value={s.timeout}>{#each [2,3,4,6,8,12] as n}<option value={n}>{n} с</option>{/each}</select></label>
      <label class="setting">Повторные попытки<select bind:value={s.retries}>{#each [0,1,2] as n}<option value={n}>{n}</option>{/each}</select></label>
      <label class="setting">Максимальный пинг<select bind:value={s.maximum}><option value={0}>Без ограничения</option>{#each [100,200,300,500,1000,2000] as n}<option value={n}>{n} мс</option>{/each}</select></label>
      <p class="note">Пинг включает подключение и первый ответ MTProto. Дата обнаружения показывает, когда программа впервые увидела ссылку. Новые параметры проверки применятся при следующем запуске поиска.</p>
    {:else if tab===2}
      <p class="note">Подойдут TXT, JSON, HTML, ссылка на файл GitHub или публичный канал t.me. Используй HTTPS.</p>
      <form class="row providerForm" on:submit|preventDefault={addSource}>
        <input placeholder="Название" aria-label="Название источника" maxlength="40" bind:value={srcName}/>
        <input placeholder="https://…" aria-label="Адрес источника" maxlength="2048" bind:value={srcInput} required/>
        <button class="soft" disabled={testing||running}><Plus size={16}/>Добавить</button>
      </form>
      {#each s.sources as p,i (p.url)}
        <div class="setting provider">
          <label class="toggle"><input type="checkbox" aria-label={p.name} disabled={testing||running} bind:checked={p.enabled}/></label>
          <div class="spacer"><b>{p.name}</b><small title={p.url}>{p.url}</small><small class:error={!!p.status&&p.status!=='Загрузка…'}>{p.status||(p.count!==undefined?p.count+' ссылок':'Ещё не проверяли')}</small></div>
          <button class="icon" title="Проверить источник" aria-label="Проверить источник" disabled={testing||running} on:click={()=>trySources([p])}><RefreshCw size={16}/></button>
          <button class="icon" title="Удалить источник" aria-label="Удалить источник" disabled={testing||running} on:click={()=>s.sources=s.sources.filter((_,idx)=>idx!==i)}><Trash2 size={16}/></button>
        </div>
      {/each}
      <div class="row btns"><button disabled={testing||running} on:click={()=>s.sources=[...s.sources,...defaults().sources.filter(a=>!s.sources.some(b=>a.url===b.url))]}><RotateCcw size={15}/>Вернуть стандартные</button>
      <button class="soft" disabled={testing||running} on:click={()=>trySources(s.sources)}><RefreshCw size={15}/>Проверить все</button></div>
    {:else}
      <div class="about">
        <img src="/mark.svg" alt="" width="58"/><h1>LTV <em>TGProxy</em></h1>
        <p>Опять ничего не работает? Сейчас посмотрим.</p>
        <small>Версия {version} · LeadER TV</small>
      </div>
      <p class="note">Проверка отправляет запрос MTProto через публичные прокси. Их операторы видят твой IP и время подключения. Ответ подтверждает доступность на момент проверки. Ссылки, включая пароли SOCKS5, хранятся локально. Результаты для другой сети могут отличаться.</p>
      <div class="row btns"><button class="soft" on:click={()=>go('site')}>leadertv.ru <ArrowUpRight size={15}/></button><button class="soft" on:click={()=>go('repo')}>Исходники <ExternalLink size={15}/></button><button class="soft" on:click={()=>go('release')}>GitHub Releases <Download size={15}/></button></div>
      <button class="credits" on:click={()=>go('geo')}>IP Geolocation by DB-IP · CC BY 4.0 · IPv4, декабрь 2026</button>
    {/if}
    <button class="primary full" disabled={installing} on:click={close}>Готово</button>
  {:else if modal==='support'}
    <div class="about"><HeartHandshake size={42} color="var(--accent)"/><h3>Поддержать на дошик и пиво</h3><p>Спасибо, что помогаешь развивать LTV TGProxy!</p></div>
    <button class="primary full" on:click={()=>go('boosty')}><Heart size={18}/>Поддержать на Boosty <ArrowUpRight size={17}/></button>
    {#if card.length===16}<div class="bank row"><div><small>Сбер</small><strong>{card.match(/.{4}/g)?.join(' ')}</strong></div><button class="icon" title="Скопировать номер" aria-label="Скопировать номер" on:click={()=>copy(card)}><Copy size={18}/></button></div>{/if}
  {:else if modal==='qr'}
    <h2>QR-код прокси</h2>
    <div class="tabs"><button class:chosen={format==='https'} on:click={()=>format='https'}>Камера · t.me</button><button class:chosen={format==='tg'} on:click={()=>format='tg'}>Telegram · tg://</button></div>
    {#if qr}<img class="qr" src={qr} alt="QR-код для подключения к прокси"/>{/if}
    <div class="center"><b>{current.host}:{current.port}</b><p>{region(current.country)} · {current.kind}</p></div>
    <div class="row btns"><button class="soft" on:click={()=>copy(qrData)}><Copy size={15}/>Ссылка</button><button class="soft" disabled={!qr} on:click={saveQR}><Download size={15}/>Сохранить PNG</button></div>
    <button class="primary full" on:click={()=>go(current.link)}><Send size={16}/>Открыть в Telegram</button>
  {:else if modal==='details'}
    <h2>О прокси</h2>
    <div class="setting"><b>{current.host}:{current.port}</b><Status ms={current.ms} checked={current.checked}/></div>
    <div class="setting">Источник <strong>{current.origin}</strong></div>
    <div class="setting">Впервые обнаружен <strong>{when(current.first)}</strong></div>
    <div class="setting">Последний ответ <strong>{current.lastGood?when(current.lastGood):'Пока нет'}</strong></div>
    <div class="setting">Успешные проверки <strong>{current.history.filter(Boolean).length} из {current.history.length}</strong></div>
    <label class="setting">Название<input placeholder="Например, Домашний" maxlength="48" bind:value={draft}/></label>
    {#if current.manual}<button class="error" on:click={removeManual}><Trash2 size={16}/>Удалить из списка и избранного</button>{/if}
    <button class="primary full" on:click={changeName}><Check size={17}/>Сохранить</button>
  {:else if modal==='add'}
    <h2>{favs?'Импорт избранного':'Добавить прокси'}</h2>
    <p class="note">Вставь ссылки t.me или tg:// для MTProto и SOCKS5. Можно загрузить список из файла TXT, HTML или JSON до 4 МБ.</p>
    <textarea aria-label="Ссылки на прокси" placeholder="https://t.me/proxy?server=…" bind:value={input}></textarea>
    <div class="row btns"><button class="soft" on:click={loadFile}><Upload size={15}/>Из файла</button><button class="primary" disabled={!input.trim()||running} on:click={add}><Plus size={16}/>Добавить</button></div>
  {:else if modal==='clear'}
    <h2>Очистить избранное?</h2>
    <p class="note">Уберу звёздочки со всех сохранённых прокси. Общий список останется.</p>
    <div class="row btns"><button class="soft" on:click={close}>Отмена</button><button class="primary" on:click={()=>{s.rows.forEach(r=>r.favorite=false);s.rows=s.rows;close()}}>Очистить</button></div>
  {/if}
  {#if toast}<div class="toast" role="status">{toast}</div>{/if}
</dialog>
{#if toast&&!modal}<div class="toast" role="status">{toast}</div>{/if}
