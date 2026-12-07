const t=(await (await fetch('http://127.0.0.1:9224/json')).json())[0];const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const q=async e=>{try{const r=await send('Runtime.evaluate',{expression:e,returnByValue:true});return r.result.result.value}catch{return null}};
for(let round=0;round<3;round++){
  const t0=Date.now();
  await send('Page.reload',{ignoreCache:round===0});
  let cards=0,elapsed=0,text='';
  for(let i=0;i<200;i++){
    await new Promise(r=>setTimeout(r,100));
    const v=await q(`JSON.stringify({cards:document.querySelectorAll('[id^="account-"]').length,ready:document.readyState,perf:performance.now(),text:document.body.innerText.slice(0,120)})`);
    if(v){const x=JSON.parse(v);cards=x.cards;elapsed=Date.now()-t0;text=x.text;if(cards>=80&&x.ready==='complete')break;}
  }
  console.log(JSON.stringify({round,elapsedMs:elapsed,cards,text:text.replace(/\n/g,'|')}));
}
ws.close();
