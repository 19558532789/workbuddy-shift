const t = (await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws = new WebSocket(t.webSocketDebuggerUrl); let id=0;
const send=(method,params={})=>new Promise(res=>{const mid=++id;const h=ev=>{const m=JSON.parse(ev.data);if(m.id===mid){ws.removeEventListener('message',h);res(m);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method,params}));});
await new Promise(r=>ws.addEventListener('open',r));
await send('Runtime.enable');
const expr = `import('/workbuddy-shift/assets/index-nYs37hER.js').then(()=>'OK').catch(e=>'ERR '+e.message+'\\n'+e.stack)`;
const r=await send('Runtime.evaluate',{expression:expr,awaitPromise:true,returnByValue:true});
console.log(JSON.stringify(r.result?.result?.value));
ws.close();
