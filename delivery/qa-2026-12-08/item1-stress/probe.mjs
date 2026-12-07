const pages=(await (await fetch('http://127.0.0.1:9224/json')).json()).filter(x=>x.type==='page');console.log(pages.map(p=>p.url));
const t=pages[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;const send=(m,p={})=>new Promise(r=>{const i=++id;const h=e=>{const j=JSON.parse(e.data);if(j.id===i){ws.removeEventListener('message',h);r(j)}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:i,method:m,params:p}))});await new Promise(r=>ws.addEventListener('open',r));const q=async e=>(await send('Runtime.evaluate',{expression:e,returnByValue:true,awaitPromise:true})).result.result.value;
console.log(await q(`JSON.stringify({url:location.href,text:document.body.innerText.slice(0,300),cards:document.querySelectorAll('[data-account-id], article').length})`));
ws.close();
