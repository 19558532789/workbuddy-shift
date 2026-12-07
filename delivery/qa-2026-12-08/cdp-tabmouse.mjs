const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
await send('Input.dispatchMouseEvent',{type:'mousePressed',x:378,y:592,button:'left',clickCount:1});
await send('Input.dispatchMouseEvent',{type:'mouseReleased',x:378,y:592,button:'left',clickCount:1});
await new Promise(r=>setTimeout(r,1500));
const r=await send('Runtime.evaluate',{expression:`JSON.stringify({tabs:Array.from(document.querySelectorAll('[role="tab"]')).map(e=>[e.textContent,e.getAttribute('data-state')]),rows:document.querySelectorAll('[data-session-id]').length,text:document.body.innerText.slice(-900)})`,returnByValue:true});
console.log(r.result.result.value);ws.close();
