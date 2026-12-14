<script lang="ts">
  export let ms:number|null;
  export let checked:number;
  export let busy=false;
</script>
{#if ms!==null}
 <span class="ping" class:average={ms>100&&ms<=200} class:slow={ms>200&&ms<=400} class:bad={ms>400}>
  <i><b></b><b></b><b></b><b></b></i>{ms} мс
 </span>
{:else}
 <small>{busy?'Проверка…':checked?'Нет ответа':'Не проверен'}</small>
{/if}
<style>
  .ping{display:inline-flex;align-items:center;color:var(--green);font-weight:650;gap:8px;font-variant-numeric:tabular-nums;white-space:nowrap}
  .average{color:var(--warn)}.slow{color:#eb873b}.bad{color:var(--accent)}
  i{display:flex;align-items:end;gap:2px;height:13px}b{width:3px;height:4px;background:currentColor;border-radius:2px}
  b:nth-child(2){height:7px}b:nth-child(3){height:10px}b:last-child{height:13px}
  .average b:last-child,.slow b:nth-child(n+3),.bad b:nth-child(n+2){opacity:.25}
</style>
