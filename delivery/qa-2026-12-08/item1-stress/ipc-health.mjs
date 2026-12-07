const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
for(const cmd of ['get_settings','get_app_status']){
 const r=await send('Runtime.evaluate',{expression:`(async()=>{const t=performance.now();try{const x=await window.__TAURI_INTERNALS__.invoke('${cmd}');return JSON.stringify([performance.now()-t,Object.keys(x||{}).slice(0,5)])}catch(e){return 'ERR '+e}})()`,awaitPromise:true,returnByValue:true});
 console.log(cmd, r.result?.result?.value || JSON.stringify(r.result?.exceptionDetails)?.slice(0,100));
}
ws.close();
