const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));const q=async e=>(await send('Runtime.evaluate',{expression:e,returnByValue:true})).result.result.value;
console.log(await q(`JSON.stringify({w:innerWidth,h:innerHeight,dpr:devicePixelRatio,text:document.body.innerText.slice(0,220),cards:document.querySelectorAll('[id^="account-"]').length,perf:performance.now(),timing:performance.getEntriesByType('navigation')[0]?.duration})`));
ws.close();
