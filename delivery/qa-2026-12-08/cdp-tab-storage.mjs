const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
await send('Runtime.evaluate',{expression:`Array.from(document.querySelectorAll('[role="tab"],button')).find(e=>e.textContent.includes('会话资产'))?.click()`});
await new Promise(r=>setTimeout(r,2000));
const r=await send('Runtime.evaluate',{expression:`JSON.stringify({url:location.href,text:document.body.innerText.slice(0,1200),scrollWidth:document.documentElement.scrollWidth,clientWidth:document.documentElement.clientWidth,rows:document.querySelectorAll('[data-session-id]').length})`,returnByValue:true});
console.log(r.result.result.value);ws.close();
