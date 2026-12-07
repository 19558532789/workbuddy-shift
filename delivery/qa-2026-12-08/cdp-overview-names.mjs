const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const r=await send('Runtime.evaluate',{expression:`JSON.stringify({cursor:[...document.querySelectorAll('[data-overview-row] button')].slice(0,4).map(b=>[b.textContent.trim(),b.getAttribute('aria-label'),getComputedStyle(b).cursor]),rowCursor:getComputedStyle(document.querySelector('[data-overview-row]')).cursor,rowClass:document.querySelector('[data-overview-row]').className})`,returnByValue:true});
console.log(r.result.result.value);ws.close();
