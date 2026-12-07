const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const q=async e=>(await send('Runtime.evaluate',{expression:e,returnByValue:true})).result.result.value;
await send('Runtime.evaluate',{expression:`location.hash='#/overview'`});await new Promise(r=>setTimeout(r,800));
await send('Runtime.evaluate',{expression:`document.querySelector('[data-overview-row] button').focus()`});
await send('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,nativeVirtualKeyCode:13});
await send('Input.dispatchKeyEvent',{type:'char',key:'Enter',code:'Enter',text:'\r',windowsVirtualKeyCode:13});
await send('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,nativeVirtualKeyCode:13});
await new Promise(r=>setTimeout(r,800));
console.log('raw-enter',await q('location.hash'));
if((await q('location.hash'))==='#/overview'){
  await send('Runtime.evaluate',{expression:`document.querySelector('[data-overview-row] button').click()`});
  await new Promise(r=>setTimeout(r,800));
  console.log('click-detail0',await q('location.hash'));
}
ws.close();
