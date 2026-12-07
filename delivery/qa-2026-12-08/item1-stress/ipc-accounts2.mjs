const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const r=await send('Runtime.evaluate',{expression:`(async()=>{const a=[];for(let i=0;i<3;i++){const t=performance.now();try{const x=await window.__TAURI_INTERNALS__.invoke('get_accounts');a.push([Math.round(performance.now()-t),x.accounts?.length])}catch(e){a.push(['ERR',String(e).slice(0,40)])}}return JSON.stringify(a)})()`,awaitPromise:true,returnByValue:true});
console.log(r.result?.result?.value);ws.close();
