const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
for (const expr of ['location.href','document.querySelector("[data-account-id]")?.getAttribute("data-account-id")','document.querySelectorAll("[data-overview-row]").length','document.body.innerText.slice(0,120)']) {
 const r=await send('Runtime.evaluate',{expression:expr,returnByValue:true}); console.log(expr,'=>',JSON.stringify(r.result?.result?.value));
}
ws.close();
