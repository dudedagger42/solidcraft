// The recovery copy of unsaved work, before and after a script's export and a screenshot to its path, and after a reload.
import {start,sleep} from './lib.mjs';
const b=await start(process.argv[2]);const J=JSON.stringify;let code=2;
try{
  const p=await b.page();
  console.log('add',J(await p.cmd('parameters.add',{name:'plate_width',expression:'42 mm'})).slice(0,120));
  const both=async()=>{const f=await p.files();return {sc:f['recovery.sc'],json:f['recovery.json']};};
  let before;for(let i=0;i<240;i++){before=await both();if(before.sc&&before.json)break;await sleep(500);}
  if(!before.sc)throw new Error('no recovery copy appeared');
  await sleep(3000);before=await both();console.log('before      ',J(before));
  const refused=[];
  for(const path of ['/opfs/recovery.sc','/opfs/recovery.json']){const r=await p.cmd('parameters.export',{format:'json',path});refused.push(!!r.err);console.log('export to',path,J(r).slice(0,250));}
  const s=await p.req('ui.screenshot',{path:'/opfs/recovery.sc'});refused.push(!!s.err);console.log('screenshot  ',J(s).slice(0,250));
  const other=await p.cmd('parameters.export',{format:'json',path:'/opfs/plate.json'});console.log('other name  ',J(other).slice(0,120));
  await sleep(3000);const after=await both();console.log('after       ',J(after));
  await p.reload();await sleep(3000);const reloaded=await both();console.log('after reload',J(reloaded));
  const same=before.sc===after.sc&&before.sc===reloaded.sc;const ok=refused.every(Boolean)&&!other.err&&same;
  console.log('refused',J(refused),'recovery.sc unchanged',same,ok?'PASS':'FAIL');code=ok?0:1;
}catch(e){console.log('ERR',e.message);console.log(b.logs.slice(-15).join('\n'));}
finally{await b.stop();}
process.exit(code);
