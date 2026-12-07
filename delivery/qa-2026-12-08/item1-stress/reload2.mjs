const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));const q=async e=>{try{return (await send('Runtime.evaluate',{expression:e,returnByValue:true})).result.result.value}catch{return null}};
const t0=Date.now();await send('Page.reload',{ignoreCache:true});
let cards=0,ms=0;
for(let i=0;i<60;i++){await new Promise(r=>setTimeout(r,100));const v=await q(`JSON.stringify({c:document.querySelectorAll('[id^="account-"]').length})`);if(v){cards=JSON.parse(v).c;ms=Date.now()-t0;if(cards>0)break}}
await new Promise(r=>setTimeout(r,500));
console.log(JSON.stringify({firstCardMs:ms,cards,text:await q(`document.body.innerText.slice(-260)`)}));
ws.close();
