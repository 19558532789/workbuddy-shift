const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const r=await send('Runtime.evaluate',{expression:`(()=>{const t=Array.from(document.querySelectorAll('[role="tab"]')).find(e=>e.textContent.startsWith('会话资产')); if(!t)return null; const b=t.getBoundingClientRect(); return JSON.stringify({x:b.x,y:b.y,w:b.width,h:b.height,text:t.textContent})})()`,returnByValue:true});
console.log(r.result.result.value); ws.close();
