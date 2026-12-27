/* ------------------------------------------------------------------ basics */
const $=(s,r=document)=>r.querySelector(s),$$=(s,r=document)=>[...r.querySelectorAll(s)];
const clamp=(v,a=0,b=1)=>v<a?a:v>b?b:v,lerp=(a,b,t)=>a+(b-a)*t;
const rnd=(a=1,b)=>b===undefined?Math.random()*a:a+Math.random()*(b-a),pick=a=>a[Math.random()*a.length|0];
const noise=i=>{const v=Math.sin(i*12.9898+4.1)*43758.5453;return v-Math.floor(v)};
const win=$('#win'),DPR=()=>Math.max(2,Math.ceil(devicePixelRatio||1));
const S={amt:2,sec:'library',lib:'home',note:'design',coll:'',flt:'all',grp:'all',task:'synth',person:'amara',event:'round',card:'principles',thread:'cursors',off:false};
const calm=matchMedia('(prefers-reduced-motion: reduce)');
const A=()=>[0,.5,1,1.7][S.amt];

/* ------------------------------------------------------------------- clock
   Everything runs on this clock, so it can be stepped by hand when checking frames. */
const T={now:0,manual:false,raf:0,last:0,timers:[],loops:new Set()};
const after=(ms,fn)=>{const t={at:T.now+ms,fn};T.timers.push(t);wake();return t};
const cancel=t=>{const i=T.timers.indexOf(t);if(i>=0)T.timers.splice(i,1)};
const safe=(f,a)=>{try{return f(a)}catch(e){console.error(e.message+' '+(e.stack||'').split('\n').slice(0,4).join(' < '))}};
function advance(ms){
  T.now+=ms;
  const due=T.timers.filter(t=>t.at<=T.now);
  if(due.length){T.timers=T.timers.filter(t=>t.at>T.now);due.sort((a,b)=>a.at-b.at).forEach(t=>safe(t.fn))}
  let on=false;for(const f of[...T.loops])if(safe(f,ms/1000))on=true;
  return on||T.timers.length>0}
function frame(now){T.raf=0;const dt=clamp(now-T.last,1,34);T.last=now;if(advance(dt)&&!T.raf)T.raf=requestAnimationFrame(frame)}
function wake(){if(T.manual||T.raf)return;T.last=performance.now();T.raf=requestAnimationFrame(frame)}

/* a spring that never overshoots, solved exactly; w sets how quickly it arrives */
class Sp{
  constructor(v=0,w=30){this.v=this.t=v;this.d=0;this.w=w}
  to(t,w){this.t=t;if(w)this.w=w;return this}
  set(v){this.v=this.t=v;this.d=0;return this}
  step(dt){
    const a=this.v-this.t;if(!a&&!this.d)return false;
    const b=this.d+this.w*a,e=Math.exp(-this.w*dt);
    this.v=this.t+(a+b*dt)*e;this.d=(b-this.w*(a+b*dt))*e;
    if(Math.abs(this.v-this.t)<.04&&Math.abs(this.d)<2){this.v=this.t;this.d=0;return false}
    return true}
}

/* ------------------------------------------------------------- the fortress
   Cut into thin strips. Each strip knows where stone is and where sky is. */
const FW=1160,FH=1085,FOOT=842/FH;
const FP=FORT.map(([d,e])=>[new Path2D(d),e?'evenodd':'nonzero']);
function drawFort(c,x,y,w,col){c.save();c.translate(x,y);c.scale(w/FW,w/FW);c.translate(-45,-118);c.fillStyle=col;for(const[p,r]of FP)c.fill(p,r);c.restore()}
const mk=(w,h)=>{const c=document.createElement('canvas');c.width=Math.max(1,w);c.height=Math.max(1,h);return c};
const RUNS=(()=>{
  const M=112,w=580,h=Math.round(w*FH/FW),cv=mk(w,h),c=cv.getContext('2d',{willReadFrequently:true});drawFort(c,0,0,w,'#fff');
  const im=c.getImageData(0,0,w,h).data,out=[];
  for(let i=0;i<M;i++){
    const y=Math.min(h-1,Math.round((i+.5)*h/M)),r=[];let s=-1;
    for(let x=0;x<=w;x++){const on=x<w&&im[(y*w+x)*4+3]>120;if(on&&s<0)s=x;else if(!on&&s>=0){if(r.length&&s-r[r.length-1][1]<2)r[r.length-1][1]=x;else if(x-s>1)r.push([s,x]);s=-1}}
    r.forEach((q,k)=>out.push({i,k,u0:k/r.length,u1:(k+1)/r.length,v0:i/M,v1:(i+1)/M,a:q[0]/w,b:q[1]/w}))}
  out.M=M;return out})();
/* where a strip of the fortress sits when the fortress is drawn in this box; anything below foot is buried */
const inFort=(b,q)=>{const y=v=>Math.min(b.foot,b.y+b.h*v);return[b.x+b.w*q.a,b.x+b.w*q.b,y(q.v0),y(q.v1)]};

const K={cv:null,lit:false,box:null,off:[],hold:0,my:-1,inside:false,next:0,
  get q(){return RUNS.filter(q=>q.v1<=FOOT+.002).map(q=>({...q,v0:q.v0/FOOT,v1:Math.min(1,q.v1/FOOT),raw:q}))},
  mount(cv){
    this.cv=cv;this.lit=false;this.off=new Float32Array(200);if(!cv){this.c=null;return}
    const d=this.d=DPR(),W=this.W=cv.clientWidth,H=this.H=cv.clientHeight;cv.width=W*d;cv.height=H*d;this.c=cv.getContext('2d');
    const h=H*.92,w=this.w=h*FW/(FH*FOOT);this.x=W-w-Math.max(30,W*.045);this.y=H-h;
    this.sp=['#fff','#1fff95','#ff2d9b','#181818'].map(col=>{const s=mk(W*d,H*d),c=s.getContext('2d');c.scale(d,d);drawFort(c,this.x,this.y,w,col);return s});
    {const s=mk(W*d,H*d),c=s.getContext('2d');c.scale(d,d);c.translate(this.x,this.y);c.scale(w/FW,w/FW);c.translate(-45,-118);c.strokeStyle='#fff';c.lineWidth=1.500*FW/w;for(const[p]of FP)c.stroke(p);this.sp.push(s)}
    this.draw()},
  /* the fortress' box in window coordinates */
  geo(){const r=this.cv.getBoundingClientRect(),w=win.getBoundingClientRect(),x=r.left-w.left+this.x,y=r.top-w.top+this.y;return{x,y,w:this.w,h:this.w*FH/FW,foot:r.bottom-w.top}},
  at(q){return inFort(this.geo(),q.raw||q)},
  /* the smooth drawing, and where it stands in the window */
  get art(){return{cv:this.sp[0],ox:this.x,oy:this.y,...this.geo()}},
  move(y,on){this.inside=on;this.my=y;wake()},
  slip(){if(!this.cv||!A())return;const n=Math.ceil(this.H/4),a=rnd(n*.15,n*.8)|0,l=rnd(3,9)|0,s=rnd(7,22)*pick([-1,1])*A();for(let i=a;i<a+l&&i<n;i++)this.off[i]=s*(i%2?1:.55);this.hold=T.now+rnd(80,170);wake()},
  tick(){
    if(!this.cv||!this.cv.isConnected)return false;if(T.now<this.next)return this.inside||this.live;this.next=T.now+42;
    let live=0;const n=Math.ceil(this.H/4),k=A();
    for(let i=0;i<n;i++){
      const q=this.inside&&k?Math.max(0,1-Math.abs(i*4+2-this.my)/(26+16*k)):0;
      if(q>0)this.off[i]=Math.random()<.7?Math.round(rnd(-1,1)*56*q*k):0;
      else if(T.now>this.hold)this.off[i]=Math.abs(this.off[i])<2?0:this.off[i]*.35;
      if(this.off[i])live=1}
    this.live=live||T.now<this.hold;this.draw();return this.inside||this.live},
  draw(){
    const{c,d,W,H,cv}=this;if(!c)return;c.clearRect(0,0,cv.width,cv.height);const base=this.sp[this.lit?win.classList.contains('away')?4:0:3],w=W*d;
    for(let i=0,n=Math.ceil(H/4);i<n;i++){
      const y=i*4*d,h=Math.min(4*d,cv.height-y),o=Math.round(this.off[i]*d);if(h<=0)break;
      if(o){const e=Math.round(clamp(Math.abs(this.off[i])*.22,1.5,7)*d)*Math.sign(o);c.drawImage(this.sp[2],0,y,w,h,o-e,y,w,h);c.drawImage(this.sp[1],0,y,w,h,o+e,y,w,h);c.drawImage(this.sp[0],0,y,w,h,o,y,w,h)}
      else c.drawImage(base,0,y,w,h,0,y,w,h)}}
};
T.loops.add(()=>K.tick());

/* -------------------------------------------------------- the white block
   There is one, and it marks where you are. It rests on an element, and when
   you move it comes apart into strips, travels, and closes again. */
function boxOf(el){
  const r=el.getBoundingClientRect(),w=win.getBoundingClientRect(),c=getComputedStyle(el);
  return{x:r.left-w.left,y:r.top-w.top,w:r.width,h:r.height,r:[c.borderTopLeftRadius,c.borderTopRightRadius,c.borderBottomRightRadius,c.borderBottomLeftRadius].map(parseFloat)}}
const part=(g,q)=>[g.x+g.w*q.u0,g.x+g.w*q.u1,g.y+g.h*q.v0,g.y+g.h*q.v1];
const strips=n=>Array.from({length:n},(_,i)=>({u0:0,u1:1,v0:i/n,v1:(i+1)/n}));
const tile=(q,r)=>({q,x0:new Sp(r[0]),x1:new Sp(r[1]),y0:new Sp(r[2]),y1:new Sp(r[3])});

const B={el:null,last:null,fly:null,cv:$('#fly'),next:null,
  size(){const d=this.d=DPR();this.cv.width=win.clientWidth*d;this.cv.height=win.clientHeight*d;this.c=this.cv.getContext('2d')},
  /* set it down without travelling */
  put(el){if(!el)return;this.drop();this.el=el;el.classList.add('at');if(el===K.cv){K.lit=true;K.draw()}else this.last=boxOf(el);L.cast()},
  drop(){cancel(this.next);if(this.fly)this.let_(this.fly);if(this.fly&&this.fly.to)this.fly.to.classList&&this.fly.to.classList.remove('to');this.fly=null;if(this.el){this.el.classList.remove('at','dim');if(this.el===K.cv){K.lit=false;K.draw()}}this.el=null;this.c&&this.c.clearRect(0,0,this.cv.width,this.cv.height)},
  /* pick it up from wherever it is, in pieces */
  lift(h=0){
    if(this.fly)return;const el=this.el;let list;
    let src=null;
    if(el&&el===K.cv&&el.isConnected){src=K.art;list=K.q.map(q=>tile(q,K.at(q)));K.lit=false;K.draw()}
    else{const f=el&&el.isConnected?boxOf(el):this.last||{x:0,y:0,w:0,h:0},n=clamp(Math.round(Math.max(f.h,h)/7),3,24);list=strips(n).map(q=>tile(q,part(f,q)))}
    if(el){el.classList.remove('at','dim');if(el!==K.cv)el.classList.add('to')}this.el=null;this.fly={to:null,t:0,tiles:list,src,left:el&&el!==K.cv?el:null};this.paint()},
  let_(f){if(f.left){if(f.left!==f.to||!f.lit)f.left.classList.remove('to');f.left=null}},
  go(el,then){
    if(!el)return;cancel(this.next);
    if(!this.fly&&this.el===el)return then&&then(el);
    if(this.fly&&this.fly.to===el){this.fly.then=then||this.fly.then;return}
    const box=el===K.cv||el.fort?null:boxOf(el);this.lift(box?box.h:0);const f=this.fly;
    if(f.to&&f.to.classList)f.to.classList.remove('to');
    if((el===K.cv||el.fort)&&f.tiles[0].q.a===undefined)f.tiles=K.q.map(q=>tile(q,this.sample(q)));
    f.to=el;f.t=0;f.then=then;f.lit=false;f.a0=0;this.aim();this.paint();wake()},
  /* the spot a piece would occupy in the shape the block has right now */
  sample(q){const v=(q.v0+q.v1)/2,t=this.fly.tiles.find(t=>v>=t.q.v0&&v<t.q.v1)||this.fly.tiles[0],k=(q.v0-t.q.v0)/(t.q.v1-t.q.v0),m=(q.v1-t.q.v0)/(t.q.v1-t.q.v0);
    return[lerp(t.x0.v,t.x1.v,q.u0),lerp(t.x0.v,t.x1.v,q.u1),lerp(t.y0.v,t.y1.v,k),lerp(t.y0.v,t.y1.v,m)]},
  spot(q){const f=this.fly;return f.to===K.cv?K.at(q):f.to.fort?inFort(f.to.fort,q.raw||q):part(this.goal||(this.goal=boxOf(f.to)),q)},
  aim(){
    const f=this.fly;this.goal=null;let ax=0,ay=0,bx=0,by=0,n=f.tiles.length;
    for(const t of f.tiles){const g=this.spot(t.q);ax+=t.x0.v+t.x1.v;ay+=t.y0.v+t.y1.v;bx+=g[0]+g[1];by+=g[2]+g[3]}
    const dx=(bx-ax)/2/n,dy=(by-ay)/2/n,s=Math.abs(dx)+Math.abs(dy)||1,dist=Math.hypot(dx,dy);
    /* the last strip arrives after T seconds: a fifth for a neighbour, under half for the longest trip */
    const T_=lerp(.18,.38,clamp(dist/850))*[.85,.95,1,1.150][S.amt]+(n>60?.05:0),keen=[0,.28,.48,.6][S.amt],x=2.300+1.050*Math.log(Math.max(6,dist));
    for(const t of f.tiles){
      const v=(t.q.v0+t.q.v1)/2,lead=Math.abs(dy)/s*(dy>0?v:1-v)+Math.abs(dx)/s*noise(t.q.i===undefined?Math.round(v*97):Math.floor(t.q.i/4)),lag=clamp(1-lead);
      const at=T_*(1-keen*(1-lag)),hold=f.t0||!S.amt?0:Math.min(at*.3,lag*(n>60?.09:.022)),w=x/(at-hold);
      t.wait=hold*1000;t.x0.w=w*(dx<-1?1.300:1);t.x1.w=w*(dx>1?1.300:1);t.y0.w=t.y1.w=w}
    f.t0=1},
  tick(dt){
    const f=this.fly;if(!f)return false;
    const sure=f.to&&(f.to.fort||f.to.isConnected);if(sure)this.goal=null;f.t+=dt;let far=0,sum=0;
    for(const t of f.tiles){
      if(sure){const g=this.spot(t.q);t.x0.t=g[0];t.x1.t=g[1];t.y0.t=g[2];t.y1.t=g[3];sum+=Math.abs(t.x0.v-g[0])+Math.abs(t.x1.v-g[1])+Math.abs(t.y0.v-g[2])}
      if(t.wait>0){t.wait-=dt*1000;far=9;continue}
      for(const s of[t.x0,t.x1,t.y0,t.y1]){s.step(dt);far=Math.max(far,Math.abs(s.v-s.t))}}
    /* the words on the target turn black once the white is mostly there */
    if(sure&&f.left&&f.a0&&sum<f.a0*.74)this.let_(f);
    if(sure&&!f.lit){f.a0=f.a0||sum;if(sum<f.a0*.42){f.lit=true;f.to.classList&&f.to.classList.add('to')}}
    this.paint();L.cast();
    if(sure&&(far<1.200||f.t>1.4)){this.land();return!!this.fly}
    return far>.05||!!f.to},
  paint(){
    const{c,d,cv}=this,f=this.fly,k=Math.min(1.35,A()),R=[];c.clearRect(0,0,cv.width,cv.height);if(!f)return;
    const s=v=>Math.round(v*d),r=this.goal?this.goal.r:[0,0,0,0],thin=f.tiles.length>60?.5*d:0,end=f.to===K.cv&&K.cv?K.art:f.to?f.to.art:f.src,near=(a,b)=>Math.abs(a.v-a.t)+Math.abs(b.v-b.t)<1.200,still=[];
    for(const t of f.tiles){
      const w=t.q.raw&&(t.wait>0?f.src:end&&near(t.x0,t.y0)&&near(t.x1,t.y1)?end:null);if(w){still.push([w,t.q.raw]);continue}
      const x0=s(t.x0.v),x1=s(t.x1.v),y0=thin?t.y0.v*d:s(t.y0.v),y1=thin?t.y1.v*d+thin:s(t.y1.v);if(x1<=x0||y1-thin<=y0+.05)continue;
      R.push([x0,y0,x1-x0,y1-y0,clamp((t.x0.d+t.x1.d)*.0017,-5,5)*k*d,clamp((t.y0.d+t.y1.d)*.001,-2,2)*k*d,t.q])}
    if(k){c.fillStyle='#ff2d9b';for(const[x,y,w,h,a,b]of R)if(Math.abs(a)+Math.abs(b)>.6)c.fillRect(x-a,y-b,w,h);
      c.fillStyle='#1fff95';for(const[x,y,w,h,a,b]of R)if(Math.abs(a)+Math.abs(b)>.6)c.fillRect(x+a,y+b,w,h)}
    c.fillStyle='#fff';c.beginPath();
    for(const[x,y,w,h,,,q]of R){const m=Math.min(h,w/2),z=(on,i)=>on?Math.min(m,r[i]*d):0,q0=!thin&&q.v0===0,q1=!thin&&q.v1>.999;
      if(q0||q1)c.roundRect(x,y,w,h,[z(q0,0),z(q0,1),z(q1,2),z(q1,3)]);else c.rect(x,y,w,h)}
    c.fill();
    for(const[w,q]of still){const x=w.w*q.a*d-4*d,y=w.h*q.v0*d,W=w.w*(q.b-q.a)*d+8*d,H=w.h*(q.v1-q.v0)*d;c.drawImage(w.cv,w.ox*d+x,w.oy*d+y,W,H,w.x*d+x,w.y*d+y,W,H)}},
  land(){
    const f=this.fly,el=f.to;this.let_(f);this.fly=null;this.c.clearRect(0,0,this.cv.width,this.cv.height);
    if(el.fort){this.fly={...f,to:null,t0:0,src:el.art};this.paint();f.then&&f.then();return}
    el.classList.remove('to');el.classList.add('at');this.el=el;
    if(el===K.cv){K.lit=true;K.draw()}else{this.last=boxOf(el);nudge(el)}
    L.cast();f.then&&f.then(el)},
  /* the lamp fails for a moment */
  dark(v){L.k=v?.1:L.on();if(this.el&&this.el===K.cv){K.lit=!v;K.draw()}else if(this.el)this.el.classList.toggle('dim',v);L.cast()},
  blink(n=7){if(!A())return this.dark(false);let i=0;const step=()=>{if(++i>n)return this.dark(false);this.dark(Math.random()<.55);after(rnd(26,95),step)};step()},
  /* a part of the screen was redrawn: find the same place again by its key */
  relink(){
    const find=k=>k&&$$('.t[data-k]').find(e=>e.dataset.k===k);
    if(this.el&&!this.el.isConnected){const e=find(this.el.dataset.k);this.el=null;if(e){this.el=e;e.classList.add('at');this.last=boxOf(e)}else this.lift()}
    const f=this.fly;if(f&&f.to&&!f.to.fort&&!f.to.isConnected){const e=find(f.to.dataset.k);f.to=e||null;e&&f.lit&&e.classList.add('to')}}
};
T.loops.add(dt=>B.tick(dt));

/* ------------------------------------------------------------------- light
   The white is the only light in the room. Stones close to it are brighter and
   catch it on the edge that faces it; far away they sink into the dark. */
const grey=v=>`rgb(${v},${v},${v})`;
const L={list:[],k:1,
  on:()=>S.off?.42:win.classList.contains('away')?.5:1,
  scan(){
    const w=win.getBoundingClientRect();
    this.list=$$('.st,.lit',win).map(e=>{const r=e.getBoundingClientRect(),c=getComputedStyle(e),n=(k,d)=>{const v=parseFloat(c.getPropertyValue(k));return isNaN(v)?d:v};
      return{e,x0:r.left-w.left,y0:r.top-w.top,x1:r.right-w.left,y1:r.bottom-w.top,up:n('--up',0),lk:n('--lk',1),txt:e.classList.contains('lit')}});
    if(B.el&&B.el!==K.cv&&B.el.isConnected)B.last=boxOf(B.el);this.cast()},
  /* the outline of the white, wherever it is right now */
  from(){
    const f=B.fly;
    if(f){const n=f.tiles.length;let a=0,c=0,m=0,v=0;for(const t of f.tiles){a+=t.x0.v;c+=t.x1.v;m+=(t.y0.v+t.y1.v)/2}a/=n;c/=n;m/=n;for(const t of f.tiles)v+=Math.abs((t.y0.v+t.y1.v)/2-m);v=Math.max(6,2*v/n);return[a,m-v,c,m+v]}
    if(!B.el)return null;if(B.el===K.cv){const g=K.geo();return[g.x+g.w*.1,g.y+g.h*.2,g.x+g.w*.95,g.foot]}
    const b=B.last;return[b.x,b.y,b.x+b.w,b.y+b.h]},
  cast(){
    const s=this.from();if(!s)return;const R=64+.6*Math.sqrt(Math.max(0,(s[2]-s[0])*(s[3]-s[1])));
    for(const o of this.list){
      const dx=o.x0>=s[2]-1?1:o.x1<=s[0]+1?-1:0,dy=o.y0>=s[3]-1?1:o.y1<=s[1]+1?-1:0,gx=dx>0?o.x0-s[2]:dx<0?s[0]-o.x1:0,gy=dy>0?o.y0-s[3]:dy<0?s[1]-o.y1:0;
      if(o.txt){const v=Math.round((176+66*Math.exp(-Math.hypot(gx,gy)/190)*this.k)/3)*3;if(v!==o.v){o.v=v;o.e.style.color=grey(v)}continue}
      const f=Math.exp(-Math.hypot(gx,gy)/R)*this.k*o.lk,v=Math.round(Math.max(6,14+o.up+23*f)),a=f<.09?0:Math.round(f*f*52)/100;
      if(v!==o.v){o.v=v;o.e.style.setProperty('--s',grey(v))}
      const e=a&&(dx||dy)&&o.lk===1?`inset ${dx&&gx>gy*.4?dx:0}px ${dy&&gy>=gx*.4?dy:0}px 0 rgba(255,255,255,${a})`:'0 0 #0000';
      if(e!==o.h){o.h=e;o.e.style.setProperty('--e',e)}
      const c=Math.round((206+38*f)/4)*4;if(c!==o.c){o.c=c;o.e.style.setProperty('--c1',grey(c));o.e.style.setProperty('--f',f.toFixed(2))}}}
};

/* ------------------------------------------------------- how stones behave */
const moving=new Set();
function slide(el,axis,sp,wait=0,end){
  for(const m of moving)if(m.el===el&&m.axis===axis){moving.delete(m);m.end&&m.end()}
  moving.add({el,axis,sp,wait,end});if(!wait||sp.v)el.style[axis]=sp.v.toFixed(2)+'px';wake()}
T.loops.add(dt=>{for(const m of moving){const{el}=m;if(m.wait>0){m.wait-=dt*1000;continue}const on=m.sp.step(dt);el.style[m.axis]=on?m.sp.v.toFixed(2)+'px':'';if(el===B.el){B.last=boxOf(el);L.cast()}if(!on||!el.isConnected){moving.delete(m);m.end&&m.end()}}return moving.size>0});
/* the block lands and its neighbours feel it */
const placed=e=>e.matches('.who,.card,.ev');
function nudge(el,p=2.6){
  const k=A();if(!k||!el.classList.contains('st')||placed(el))return;const o=boxOf(el),kids=[...el.parentElement.children],at=kids.indexOf(el);
  kids.forEach((e,i)=>{if(e===el||!e.classList.contains('st'))return;const b=boxOf(e),row=Math.abs(b.y-o.y)<3,a=p*Math.min(1.3,k)*Math.pow(.56,Math.abs(i-at)-1);if(a<.35)return;
    const sp=new Sp(0,36);sp.d=(row?b.x>o.x:b.y>o.y)?a*98:-a*98;slide(e,row?'left':'top',sp)})}
/* a new set of stones slips into line */
function settle(els){const k=A();if(!k)return;const step=Math.min(9,150/els.length);els.forEach((e,i)=>{const s=new Sp(rnd(5,20)*(noise(i*3+1)<.5?-1:1)*k,24);s.t=0;slide(e,placed(e)?'marginLeft':'left',s,i*step)})}
/* a loose stone moves in short held steps, then stops */
function shake(el,n=6,amp=5){const k=A();if(!k||!el||!el.isConnected)return;let i=0;const step=()=>{if(++i>n||!el.isConnected){el.style.left='';return}el.style.left=Math.round(rnd(-amp,amp)*k)+'px';after(rnd(34,62),step)};step()}

/* text that has just changed runs through other weights and widths before it settles;
   every letter keeps its own slot, so nothing around it moves */
function flick(el,{dur=300,delay=0,by=1}={}){
  if(!A()||!el||!el.isConnected)return;el._fk&&el._fk();
  const w=document.createTreeWalker(el,4),nodes=[];while(w.nextNode())if(w.currentNode.data.trim())nodes.push(w.currentNode);
  const R=document.createRange(),put=[],L=[];
  for(const n of nodes){
    const size=[],s=n.data;for(let i=0;i<s.length;i++){R.setStart(n,i);R.setEnd(n,i+1);const b=R.getBoundingClientRect();size.push(b.width)}
    const box=document.createElement('span');let word=null;
    for(let i=0;i<s.length;i++){if(/\s/.test(s[i])){word=null;box.append(s[i]);continue}
      if(!word){word=document.createElement('span');word.className='lw';box.append(word)}
      const l=document.createElement('i');l.className='l';l.style.width=size[i]+'px';l.textContent=s[i];word.append(l);L.push(l)}
    put.push([n,box])}
  put.forEach(([n,b])=>n.replaceWith(b));
  const t0=T.now+delay,D=dur*(.6+.4*A()),N=L.length||1;L.forEach((l,i)=>l._t=D*(.15+.6*i/N*by+rnd(.25)));
  let tm;const end=()=>{cancel(tm);put.forEach(([n,b])=>b.isConnected&&b.replaceWith(n));el._fk=null};el._fk=end;
  const step=()=>{const t=T.now-t0;let left=0;for(const l of L){if(t>=l._t){l.className='l';continue}left++;l.className=t<0||Math.random()<.24?'l':'l '+pick(['v1','v2','v3','v4'])}
    if(!left||!el.isConnected)return end();tm=after(42,step)};
  step()}
