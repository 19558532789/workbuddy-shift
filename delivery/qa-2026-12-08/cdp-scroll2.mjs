const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
await send('Runtime.evaluate',{expression:`document.querySelector('main').scrollTop = 760`});
await new Promise(r=>setTimeout(r,400));
const r=await send('Runtime.evaluate',{expression:`JSON.stringify({top:document.querySelector('main').scrollTop,left:document.querySelector('main').scrollLeft,client:document.querySelector('main').clientWidth,scroll:document.querySelector('main').scrollWidth})`,returnByValue:true});
console.log(r.result.result.value);ws.close();
