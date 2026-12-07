const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));const q=async e=>{try{return (await send('Runtime.evaluate',{expression:e,returnByValue:true})).result.result.value}catch{return null}};
const t0=Date.now();await send('Page.reload',{ignoreCache:false});let first=0,full=0,c=0;
for(let i=0;i<300;i++){await new Promise(r=>setTimeout(r,100));const v=await q(`document.querySelectorAll('[id^="account-"]').length`);if(v){c=Number(v);if(c>0&&!first)first=Date.now()-t0;if(c>=80){full=Date.now()-t0;break}}}
console.log(JSON.stringify({firstMs:first,fullMs:full,cards:c,text:await q(`document.body.innerText.slice(-120)`)}));ws.close();
