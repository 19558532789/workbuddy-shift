const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const r=await send('Runtime.evaluate',{expression:`JSON.stringify({innerWidth,innerHeight,dpr:devicePixelRatio,main:[document.querySelector('main').clientWidth,ocument?0:0],mw:document.querySelector('main').scrollWidth,rows:Array.from(document.querySelectorAll('[data-overview-row]')).length,names:Array.from(document.querySelectorAll('button[aria-label*="Ctrl"]')).map(b=>({text:b.textContent,aria:b.getAttribute('aria-label'),cursor:getComputedStyle(b).cursor}))})`,returnByValue:true});
console.log(r.result.result.value);
const r2=await send('Runtime.evaluate',{expression:`(()=>{const m=document.querySelector('main');return JSON.stringify({cw:m.clientWidth,sw:m.scrollWidth,table:[...m.querySelectorAll('table')].map(t=>[t.clientWidth,t.scrollWidth])})})()`,returnByValue:true});
console.log(r2.result.result.value);ws.close();
