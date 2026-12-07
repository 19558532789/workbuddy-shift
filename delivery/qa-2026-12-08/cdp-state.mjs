const t = (await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws = new WebSocket(t.webSocketDebuggerUrl); let id=0;
const send=(method,params={})=>new Promise(res=>{const mid=++id;const h=ev=>{const m=JSON.parse(ev.data);if(m.id===mid){ws.removeEventListener('message',h);res(m);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method,params}));});
await new Promise(r=>ws.addEventListener('open',r));
for (const expr of ['typeof window.__TAURI_INTERNALS__','!!window.__TAURI__','document.querySelector("#root")?.children.length','document.querySelector("#root")?.innerHTML.slice(0,300)','Object.keys(window).filter(k=>/error|demo/i.test(k)).slice(0,20)','localStorage.length']) {
 const r=await send('Runtime.evaluate',{expression:expr,returnByValue:true}); console.log(expr,'=>',JSON.stringify(r.result?.result?.value));
}
ws.close();
