const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const r=await send('Runtime.evaluate',{expression:`(()=>{const m=document.querySelector('main');const g=document.querySelector('.grid');const b=m.getBoundingClientRect();const gb=g?.getBoundingClientRect();return JSON.stringify({innerWidth,dpr:devicePixelRatio,doc:[document.documentElement.clientWidth,document.documentElement.scrollWidth],main:[m.clientWidth,m.scrollWidth,b.width,b.x],grid:gb?[gb.width,gb.x,g.className]:null,cards:[...document.querySelectorAll('[id^="account-"]')].slice(0,3).map(e=>{const r=e.getBoundingClientRect();return [r.x,r.width]})})})()`,returnByValue:true});
console.log(r.result.result.value);ws.close();
