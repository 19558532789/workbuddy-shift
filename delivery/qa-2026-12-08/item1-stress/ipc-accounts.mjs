const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const r=await send('Runtime.evaluate',{expression:`(async()=>{const a=[];for(let i=0;i<5;i++){const t=performance.now();const x=await window.__TAURI_INTERNALS__.invoke('get_accounts');a.push([performance.now()-t,Array.isArray(x)?x.length:Object.keys(x).length]);}return JSON.stringify({has:!!window.__TAURI_INTERNALS__,runs:a})})()`,awaitPromise:true,returnByValue:true});
console.log(r.result.result.value||r.result.exceptionDetails);ws.close();
