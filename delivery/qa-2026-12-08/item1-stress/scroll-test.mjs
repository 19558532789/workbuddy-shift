const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));const q=async e=>(await send('Runtime.evaluate',{expression:e,returnByValue:true})).result.result.value;
const t0=Date.now();let last=0;
for(let i=0;i<40;i++){
  await q(`(()=>{const m=document.querySelector('main');m.scrollTop=m.scrollHeight;return m.scrollTop})()`);
  await new Promise(r=>setTimeout(r,250));
  const c=Number(await q(`document.querySelectorAll('[id^="account-"]').length`));
  if(c!==last){console.log(JSON.stringify({ms:Date.now()-t0,cards:c}));last=c;}
  if(c>=1000)break;
}
console.log('final',await q(`JSON.stringify({cards:document.querySelectorAll('[id^="account-"]').length,scroll:document.querySelector('main').scrollTop,height:document.querySelector('main').scrollHeight})`));
ws.close();
