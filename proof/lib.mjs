// Static server + minimal CDP client. Own Chrome, own scratch profile, killed at the end.
import http from 'node:http'; import fs from 'node:fs'; import path from 'node:path'; import {spawn} from 'node:child_process'; import os from 'node:os';
const T={'.html':'text/html','.js':'text/javascript','.wasm':'application/wasm','.css':'text/css','.json':'application/json','.svg':'image/svg+xml','.webmanifest':'application/manifest+json'};
export const sleep=ms=>new Promise(r=>setTimeout(r,ms));
export async function start(root){
  root=path.resolve(root);
  const srv=http.createServer((q,s)=>{let p=path.join(root,decodeURIComponent(q.url.split('?')[0]));if(!path.resolve(p).startsWith(root)){s.writeHead(403).end();return;}
    if(p.endsWith(path.sep))p=path.join(p,'index.html');
    fs.stat(p,(e,st)=>{if(e||!st.isFile()){s.writeHead(404).end();return;}s.writeHead(200,{'content-type':T[path.extname(p)]||'application/octet-stream','content-length':st.size});fs.createReadStream(p).pipe(s);});});
  await new Promise(r=>srv.listen(0,'127.0.0.1',r));
  const base=`http://127.0.0.1:${srv.address().port}/`;
  const prof=fs.mkdtempSync(path.join(os.tmpdir(),'web-proof-'));
  const ch=spawn(process.env.CHROME||'google-chrome',['--headless=new','--no-sandbox',`--user-data-dir=${prof}`,'--remote-debugging-port=0','--no-first-run','--no-default-browser-check','--disable-extensions','--disable-sync','--disable-background-networking','--use-angle=swiftshader','--enable-unsafe-swiftshader','--window-size=1200,800','about:blank'],{stdio:['ignore','ignore','pipe']});
  const ws=await new Promise((r,j)=>{let b='';ch.stderr.on('data',d=>{b+=d;const m=b.match(/ws:\/\/\S+/);if(m)r(m[0]);});ch.on('exit',c=>j(new Error('chrome exit '+c+b)));setTimeout(()=>j(new Error('no devtools '+b)),60000);});
  const s=new WebSocket(ws);await new Promise(r=>s.onopen=r);let id=0;const wait=new Map();const logs=[];
  s.onmessage=e=>{const m=JSON.parse(e.data);if(m.id){const w=wait.get(m.id);wait.delete(m.id);m.error?w[1](new Error(m.error.message)):w[0](m.result);}
    else if(m.method==='Runtime.consoleAPICalled')logs.push(m.params.args.map(a=>a.value??a.description).join(' ').slice(0,400));
    else if(m.method==='Runtime.exceptionThrown')logs.push('EXC '+(m.params.exceptionDetails.exception?.description||m.params.exceptionDetails.text).slice(0,400));};
  const cdp=(method,params={},sessionId)=>new Promise((r,j)=>{const i=++id;wait.set(i,[r,j]);s.send(JSON.stringify({id:i,method,params,sessionId}));});
  async function page(query=''){ // each page: isolated browser context = empty storage
    const {browserContextId}=await cdp('Target.createBrowserContext');
    const {targetId}=await cdp('Target.createTarget',{url:'about:blank',browserContextId,width:1200,height:800});
    const {sessionId}=await cdp('Target.attachToTarget',{targetId,flatten:true});
    const c=(m,p)=>cdp(m,p,sessionId);await c('Page.enable');await c('Runtime.enable');
    // No disk file dialogs, as in Firefox and Safari: designs save to browser storage.
    await c('Page.addScriptToEvaluateOnNewDocument',{source:'delete window.showSaveFilePicker;delete window.showOpenFilePicker;delete window.showDirectoryPicker;'});
    const ev=async(x)=>{const r=await c('Runtime.evaluate',{expression:`(async()=>{${x}})()`,awaitPromise:true,returnByValue:true});if(r.exceptionDetails)throw new Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text);return r.result.value;};
    const ready=async()=>{for(let i=0;i<960;i++){try{if(await ev(`if(!window.solidcraft)return false;await window.solidcraft.request('document.inspect',{});return true;`))return;}catch{}await sleep(250);}throw new Error('app not ready\n'+logs.slice(-20).join('\n'));};
    await c('Page.navigate',{url:base+query});await ready();
    return {c,ev,
      reload:async()=>{await c('Page.reload');await sleep(500);await ready();},
      cmd:(n,p={})=>ev(`try{return {ok:await solidcraft.execute(${JSON.stringify(n)},${JSON.stringify(p)})}}catch(e){return {err:String(e.message||e)}}`),
      req:(n,p={})=>ev(`try{return {ok:await solidcraft.request(${JSON.stringify(n)},${JSON.stringify(p)})}}catch(e){return {err:String(e.message||e)}}`),
      files:()=>ev(`const d=await navigator.storage.getDirectory();const o={};for await(const h of d.values()){if(h.kind!=='file')continue;try{const b=new Uint8Array(await(await h.getFile()).arrayBuffer());const g=new Uint8Array(await crypto.subtle.digest('SHA-256',b));o[h.name]=b.length+' bytes '+[...g].slice(0,4).map(x=>x.toString(16).padStart(2,'0')).join('')+' starts '+JSON.stringify(new TextDecoder().decode(b.slice(0,12)));}catch(e){if(e.name!=='NotFoundError')throw e;}}return o;`),
      shot:async f=>{const r=await c('Page.captureScreenshot',{format:'png'});fs.writeFileSync(f,Buffer.from(r.data,'base64'));}};
  }
  const stop=async()=>{try{await cdp('Browser.close');}catch{}await sleep(800);ch.kill();srv.close();s.close();await sleep(300);try{fs.rmSync(prof,{recursive:true,force:true,maxRetries:5});}catch{}};
  return {page,stop,logs};
}
