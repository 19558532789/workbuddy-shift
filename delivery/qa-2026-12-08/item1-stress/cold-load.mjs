const t0=Date.now();
const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));const q=async e=>{try{return (await send('Runtime.evaluate',{expression:e,returnByValue:true})).result.result.value}catch{return null}};
let first=0,full=0,cards=0;
for(let i=0;i<600;i++){
  await new Promise(r=>setTimeout(r,100));
  const v=await q(`JSON.stringify({c:document.querySelectorAll('[id^="account-"]').length,t:document.body.innerText.slice(0,120)})`);
  if(v){const x=JSON.parse(v);cards=x.c;if(cards>0&&!first)first=Date.now()-t0;if(cards>=80&&!full){full=Date.now()-t0;break;}}
}
console.log(JSON.stringify({sinceCdpMs:first,fullMs:full,cards,final:await q(`document.body.innerText.slice(-80)`)}));
ws.close();
