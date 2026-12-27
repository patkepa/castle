S.ppl='all';
/* ----------------------------------------------------------------- the pen
   In text the block is the cursor. It covers one letter, and that letter turns black. */
const Pen={host:null,el:null,typing:false,hush:false,
  on(host,el,start,focus=true){
    this.host=host;this.el=el;this.hush=true;
    host.addEventListener('beforeinput',()=>{this.typing=true});
    host.addEventListener('input',()=>{L.scan();this.sync();this.typing=false});
    if(focus)this.to(start||host);else this.set()},
  /* put the cursor at the end of something */
  to(e){const r=document.createRange(),s=getSelection();r.selectNodeContents(e);r.collapse(false);this.host.focus({preventScroll:true});s.removeAllRanges();s.addRange(r);this.set()},
  blank(){const r=this.host.getBoundingClientRect(),c=getComputedStyle(this.host),f=parseFloat(c.fontSize),l=parseFloat(c.lineHeight);return{x:r.left+parseFloat(c.paddingLeft),y:r.top+parseFloat(c.paddingTop)+(l-f*1.280)/2,w:f*.540,h:f*1.280,ch:'',font:''}},
  spot(){
    const s=getSelection();if(!s.rangeCount||!this.host.contains(s.focusNode))return this.blank();
    let n=s.focusNode,i=s.focusOffset;const r=document.createRange();
    if(n.nodeType!==3){const w=document.createTreeWalker(n,4),c=n.childNodes[i];let hit=null,x;while(x=w.nextNode()){if(c&&(c===x||c.contains(x))){hit=[x,0];break}if(!c)hit=[x,x.length]}if(!hit)return this.blank();[n,i]=hit}
    const c=getComputedStyle(n.parentElement),f=parseFloat(c.fontSize);let b=null,ch='';
    const box=(a,z)=>{r.setStart(n,a);r.setEnd(n,z);const q=[...r.getClientRects()];return q[q.length-1]};
    if(i<n.length){b=box(i,i+1);ch=/\s/.test(n.data[i])?'':n.data[i]}
    if((!b||!b.height)&&i>0){const p=box(i-1,i);b=p&&{left:p.right,top:p.top,height:p.height,width:0};ch=''}
    if(!b||!b.height)return this.blank();
    return{x:b.left,y:b.top,w:b.width>1.500?b.width:f*.540,h:b.height,ch,font:`${c.fontStyle} ${c.fontWeight} ${c.fontSize} ${c.fontFamily}`}},
  set(){const p=this.spot(),o=this.el.parentElement.getBoundingClientRect(),b=this.el.firstChild;
    this.el.style.cssText=`left:${(p.x-o.left).toFixed(2)}px;top:${(p.y-o.top).toFixed(2)}px;width:${p.w.toFixed(2)}px;height:${p.h.toFixed(2)}px`;b.style.font=p.font;b.style.lineHeight=p.h+'px';b.textContent=p.ch},
  sync(){
    const s=getSelection();if(this.hush||!this.host||!this.host.isConnected||!s.rangeCount||!this.host.contains(s.focusNode)||Find.on)return;
    if(!s.isCollapsed){if(B.el===this.el||B.fly)B.drop();this.el.style.display='none';return}
    if(this.typing){this.set();B.put(this.el);return}
    /* nothing moved: leave the block where it is, or let it finish its trip */
    const e=this.el,was=e.style.cssText,here=B.el===e||B.fly&&B.fly.to===e;if(here){this.set();if(e.style.cssText===was)return;e.style.cssText=was}
    e.style.display='';B.lift();this.set();B.go(e)}
};
document.addEventListener('selectionchange',()=>Pen.sync());

/* the outline follows as you scroll */
function toc(){const p=$('.paper'),l=$$('.toc'),h=$$('.prose h2');if(!l.length)return;const f=()=>{let i=0;const y=p.getBoundingClientRect().top+140;h.forEach((e,n)=>{if(e.getBoundingClientRect().top<y)i=n});l.forEach((e,n)=>e.classList.toggle('on',n===i))};p.addEventListener('scroll',f,{passive:true});f()}
function scrollTo_(sc,y){const s=new Sp(sc.scrollTop,16);s.t=clamp(y,0,sc.scrollHeight-sc.clientHeight);const f=dt=>{const on=s.step(dt);sc.scrollTop=s.v;if(!on||!sc.isConnected)T.loops.delete(f);return on};T.loops.add(f);wake()}

/* ------------------------------------------------------------ going places */
const HOME={note:'library',home:'library',coll:'library',task:'tasks',flt:'tasks',grp:'tasks',person:'people',ppl:'people',event:'calendar',card:'canvas',thread:'agents'};
const shown=t=>(S.flt==='all'||t.s===S.flt)&&(S.grp==='all'||t.g===S.grp);
/* redraw the open section and bring the block to its place in it */
function show(key,quiet){
  const via=B.fly&&B.fly.to&&B.fly.to.isConnected&&$('#top').contains(B.fly.to)?95:16;B.lift();const v=render();
  if(!quiet){settle($$('.wall .note,.bar .st,.row,.who,.day,.card,.lay,.pick,.cmp'));flick($('.sky .say,.prose h1,.insp h2,.evi h2,.turn:last-child h2'),{dur:260})}
  cancel(B.next);B.next=after(via,()=>{Pen.hush=false;B.go(key&&at(key)||v.at())})}
/* only the details changed */
function details(){const[s,f]={tasks:['.insp',V.taskInsp],people:['.insp',V.personInsp],calendar:['.evi',V.eventInsp]}[S.sec],e=$(s);e.innerHTML=f();flick($('h2',e),{dur:240});B.relink();L.scan()}
function go(w){
  const[k,...r]=w.split(':'),v=r.join(':'),sec=k==='tab'?v:HOME[k],same=sec===S.sec;if(!sec)return back();
  if(k==='home'||k==='tab'&&v==='library'&&same){S.lib='home';S.coll=''}
  if(k==='note'){S.lib='note';S.note=v;S.coll=''}
  if(k==='coll'){S.lib='home';S.coll=v}
  if(k==='task'){S.task=v;if(!shown(task(v)))S.flt=S.grp='all'}
  if(k==='flt'||k==='grp'){S[k]=v;const f=TASKS.find(shown);if(f&&!shown(task(S.task)))S.task=f.k}
  if(k==='person'||k==='event'||k==='card'||k==='thread')S[k]=v;
  if(k==='ppl')S.ppl=v;
  S.sec=sec;
  if(same&&at(w)&&/^(task|person|event)$/.test(k)){details();if(k==='person')wires();return B.go(at(w))}
  if(same&&k==='card'){joints();return B.go(at(w))}
  if(same&&k==='tab'&&v!=='library')return back();
  show(/^(coll|flt|grp|ppl)$/.test(k)?w:null)}
/* the block looked at something that leads nowhere; it goes back to where you were */
function back(ms=240){cancel(B.next);B.next=after(ms,()=>B.go(V[S.sec]().at()||at('tab:'+S.sec)))}

/* --------------------------------------------------------------- pointer */
let down=null,keyed=false;
win.addEventListener('pointerdown',e=>{
  if(e.button||!Find.on&&e.target.closest('#find'))return;skip();keyed=false;const t=e.target.closest('.t'),d=e.target.closest('.card,.who');
  if(e.target.closest('.keep')&&B.el!==K.cv){go('home');return}
  if(e.target.closest('.keep'))K.slip();
  if(t){if(t.matches('.lk')||!e.target.closest('[contenteditable=true],[contenteditable=plaintext-only]'))e.preventDefault();B.go(t)}
  down={x:e.clientX,y:e.clientY,el:d,l:d?parseFloat(d.style.left):0,t:d?parseFloat(d.style.top):0,drag:false};if(d&&d.matches('.card')){const c=by(CARDS,d.dataset.k.split(':')[1]);down.l=c.x;down.t=c.y};d&&d.setPointerCapture&&d.setPointerCapture(e.pointerId)});
win.addEventListener('pointermove',e=>{
  const k=$('.keep');if(k){const r=k.getBoundingClientRect(),x=e.clientX-r.left,y=e.clientY-r.top;K.move(y,x>K.x-14&&x<K.x+K.w+14&&y>K.y-10&&y<K.H)}
  if(S.sec==='calendar')ruler(e);
  if(!down||!down.el||!(e.buttons&1))return;const z=$('.board')?$('.board').k:1,dx=(e.clientX-down.x)/z,dy=(e.clientY-down.y)/z;
  if(!down.drag&&Math.hypot(dx,dy)<4)return;down.drag=true;const el=down.el,p=el.offsetParent;
  if(el.matches('.card')){const c=by(CARDS,el.dataset.k.split(':')[1]);c.x=Math.round(down.l+dx);c.y=Math.round(down.t+dy);el.style.left=`calc(${c.x}px*var(--k))`;el.style.top=`calc(${c.y}px*var(--k))`;joints()}
  else{el.style.left=Math.round(down.l+dx)+'px';el.style.top=Math.round(down.t+dy)+'px'}
  if(B.el===el){B.last=boxOf(el);L.cast()}
  if(el.matches('.who')){const f=p,q=person(el.dataset.k.split(':')[1]);q.set=1;q.xy=[(el.offsetLeft+el.offsetWidth/2-f.clientWidth/2)/f.k[0],(el.offsetTop+el.offsetHeight/2-f.clientHeight/2)/f.k[1]];wires()}});
addEventListener('pointerup',()=>{if(down&&down.drag){const w=down.el.dataset.k;L.scan();go(w);after(0,()=>{down=null})}else if(down)down.el=null});
win.addEventListener('pointerleave',()=>K.move(0,false));
win.addEventListener('click',e=>{
  if(down&&down.drag)return;const a=e.target.closest('[data-act]'),g=e.target.closest('[data-go]'),t=e.target.closest('.t');
  if(a){const[k,v]=a.dataset.act.split(':');ACT[k]?ACT[k](v):back()}else if(g&&g.dataset.go)go(g.dataset.go);else if(t)back()});
win.addEventListener('focusin',e=>{const t=keyed&&e.target.closest('.t');if(t)B.go(t)});
let ls=0;win.addEventListener('scroll',()=>{cancelAnimationFrame(ls);ls=requestAnimationFrame(()=>L.scan())},true);
/* the time under the pointer, to the quarter hour */
function ruler(e){const d=e.target.closest('.day'),r=$('.rule'),m=$('.hours em');if(!r)return;if(!d){r.style.opacity=0;m.textContent='';return}
  const s=$('.slot',d),b=s.getBoundingClientRect(),h=clamp(Math.round((8+(e.clientY-b.top)/b.height*12)*4)/4,8,20),y=s.offsetTop+(h-8)/12*s.clientHeight;r.style.cssText=`opacity:1;top:${y}px;left:${d.offsetLeft}px;width:${d.offsetWidth}px`;m.textContent=Math.abs(h-NOW)<.4?'':hm(h);m.style.top=y-s.offsetTop+'px'}

/* -------------------------------------------------------------- keyboard */
function step(dx,dy){
  const cur=B.el||B.fly&&B.fly.to;if(!cur)return;const f=cur===K.cv?L.from():null,a=f?{x:f[0],y:f[1],w:f[2]-f[0],h:f[3]-f[1]}:boxOf(cur),H=win.clientHeight;let best=null,score=1e9;
  const l=$$('.t',Find.on?$('#find'):win).filter(e=>e!==cur&&e.offsetParent&&!e.matches('.caret,.lk'));if($('.keep')&&cur!==K.cv&&!Find.on)l.push(K.cv);
  for(const e of l){
    const b=e===K.cv?(g=>({x:g.x,y:g.y,w:g.w,h:g.foot-g.y}))(K.geo()):boxOf(e);if(b.y<0||b.y+b.h>H+2)continue;
    const m=dx>0?b.x-(a.x+a.w):dx<0?a.x-(b.x+b.w):dy>0?b.y-(a.y+a.h):a.y-(b.y+b.h);if(m<-6)continue;
    const o=dx?Math.max(0,b.y-(a.y+a.h),a.y-(b.y+b.h)):Math.max(0,b.x-(a.x+a.w),a.x-(b.x+b.w)),c=dx?Math.abs(b.y+b.h/2-a.y-a.h/2):Math.abs(b.x+b.w/2-a.x-a.w/2),s=m+o*3.500+c*.12;
    if(s<score){score=s;best=e}}
  if(!best)return;best.scrollIntoView&&best.closest('.scroll')&&best.scrollIntoView({block:'nearest'});
  B.go(best);const w=best.dataset&&best.dataset.k||'';if(/^(task|person|event|card)$/.test(w.split(':')[0])&&HOME[w.split(':')[0]]===S.sec)go(w)}
addEventListener('keydown',e=>{
  skip();const k=e.key;if(k==='Tab')keyed=true;
  if((e.metaKey||e.ctrlKey)&&k.toLowerCase()==='k'){e.preventDefault();return Find.on?Find.close():Find.open()}
  if(Find.on)return Find.key(e);if(e.metaKey||e.ctrlKey||e.altKey)return;
  const ed=document.activeElement&&document.activeElement.isContentEditable;
  if(ed){
    if(document.activeElement.matches('.tt')){if(k==='Enter'){e.preventDefault();plant(true)}if(k==='Escape')plant(false);return}
    if(k==='Enter'&&document.activeElement.matches('.in')){e.preventDefault();return send()}
    if(k==='Escape'){document.activeElement.blur();if(S.sec==='library')go('home')}return}
  const d={ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1],k:[0,-1],j:[0,1]}[k];
  if(d){e.preventDefault();return step(...d)}
  if(k==='Enter'&&B.el&&B.el!==K.cv){e.preventDefault();return B.el.click()}
  if(k==='/'){e.preventDefault();return Find.open()}
  if(k==='n'){e.preventDefault();return ACT.new()}
  if(k==='x'&&S.sec==='tasks')return finish(S.task);
  if(k>='1'&&k<='6')return B.go(at('tab:'+TABS[k-1])),go('tab:'+TABS[k-1]);
  if(k==='Escape'&&S.sec==='library')go('home')});

/* ---------------------------------------------------------------- search
   It grows out of its own stone in the top course. */
const Find={on:false,i:0,
  all(){return this.list||(this.list=[...NOTES.map(n=>[n.t,'note:'+n.k,n.c]),...PEOPLE.map(p=>[p[1],'person:'+p[0],p[2]]),...EVENTS.map(e=>[e.t,'event:'+e.k,'Event']),...THREADS.map(t=>[t.t,'thread:'+t.k,'Agent']),['New task','new','Command'],['New event','newev','Command'],...TABS.map(t=>['Go to '+t[0].toUpperCase()+t.slice(1),'tab:'+t,'Command'])])},
  open(){
    if(this.on)return;this.on=true;this.list=null;this.from=(B.el||B.fly&&B.fly.to||{}).dataset;const s=boxOf($('#top .find')),f=$('#find');win.classList.add('finding');
    f.innerHTML=`<label class="q">${ic('find')}<input placeholder="Search or run a command" spellcheck="false" autocomplete="off"><span class="key">Esc</span></label><div class="hits"></div>`;
    f.style.cssText=`display:block;left:${s.x}px;top:${s.y}px;width:${s.w}px;height:${s.h}px`;this.h=new Sp(s.h,27);this.low=s.h;$('input',f).oninput=e=>this.show(e.target.value);this.show('');$('input',f).focus()},
  close(gone){
    if(!this.on)return;this.on=false;const f=$('#find');this.h.to(this.low,34);T.loops.add(this.grow);wake();$('input',f).blur();f.classList.add('shut');
    if(!gone){const k=this.from&&this.from.k,e=k?at(k):S.sec==='library'&&S.lib==='home'&&!S.coll?K.cv:null;B.go(e||V[S.sec]().at());if(k==='caret'&&Pen.host.isConnected)Pen.host.focus({preventScroll:true})}},
  grow:dt=>{const on=Find.h.step(dt),f=$('#find');f.style.height=Find.h.v+'px';if(!on){T.loops.delete(Find.grow);if(!Find.on){f.style.display='none';f.classList.remove('shut');win.classList.remove('finding');L.scan()}}return on},
  show(q){
    q=q.trim().toLowerCase();const w=q.split(/\s+/),tasks=TASKS.map(t=>[esc(t.t),'task:'+t.k,STATES[t.s]]),rank=t=>{t=t.toLowerCase();return t.startsWith(q)?0:t.includes(' '+q)?1:2};
    let l=q?[...tasks,...this.all()].filter(([t])=>w.every(x=>t.toLowerCase().includes(x))).sort((a,b)=>rank(a[0])-rank(b[0])).slice(0,8):[...NOTES.slice(0,3).map(n=>[n.t,'note:'+n.k,n.c]),['Explore Castle','task:explore','In progress'],['New task','new','Command'],['New event','newev','Command'],['Go to Calendar','tab:calendar','Command']];
    if(!l.length)l=[[`New task called “${esc(q)}”`,'plant:'+q,'Nothing else matches']];
    const lit=t=>q?t.replace(new RegExp('('+w.map(x=>x.replace(/[.*+?^${}()|[\]\\]/g,'\\$&')).join('|')+')','gi'),'<em>$1</em>'):t,h=$('#find .hits');
    h.innerHTML=l.map(([t,k,g])=>`<button class="hit t${q?' q':''}" data-k="hit:${k}" data-w="${k}"><span class="h">${lit(t)}</span><span class="n">${g}</span></button>`).join('');this.i=0;
    this.h.to(this.low+h.scrollHeight+9);T.loops.add(this.grow);wake();const a=$('.hit',h);if(B.fly||!this.shown)B.go(a);else B.put(a);this.shown=true;after(200,()=>{this.shown=this.on})},
  run(e){const w=e.dataset.w,[k,...r]=w.split(':');this.close(true);if(k==='plant'){S.flt=S.grp='all';if(S.sec!=='tasks'){S.sec='tasks'}add(r.join(':'))}else if(ACT[k])ACT[k]();else go(w)},
  key(e){const l=$$('#find .hit');if(e.key==='Escape'){e.preventDefault();return this.close()}
    if(e.key==='ArrowDown'||e.key==='ArrowUp'){e.preventDefault();this.i=(this.i+(e.key==='ArrowDown'?1:-1)+l.length)%l.length;B.go(l[this.i])}
    if(e.key==='Enter'){e.preventDefault();this.run(l[this.i])}}
};
$('#find').addEventListener('click',e=>{const h=e.target.closest('.hit');if(!Find.on)return e.stopPropagation();if(h){e.stopPropagation();Find.run(h)}});
win.addEventListener('pointerdown',e=>{if(Find.on&&!e.target.closest('#find'))Find.close()},true);

/* ----------------------------------------------------------------- tasks */
let tt=0;
function toast(t,undo){const e=$('#toast');clearTimeout(tt);e.innerHTML=`<span>${t}</span>${undo?'<button>Undo</button>':''}`;if(undo)$('button',e).onclick=()=>{e.classList.remove('in');undo()};e.classList.add('in');tt=setTimeout(()=>e.classList.remove('in'),5200)}
/* stones that change places slide there */
function flip(change){
  const y=new Map($$('.list .row').map(e=>[e.dataset.k,boxOf(e).y]));change();
  $$('.list .row').forEach(e=>{const o=y.get(e.dataset.k);if(o===undefined)return;const d=o-boxOf(e).y;if(Math.abs(d)>1){const s=new Sp(d,A()?17+rnd(9):22),mine=e===B.el;s.t=0;if(mine)e.classList.add('over');slide(e,'top',s,0,()=>e.classList.remove('over'))}})}
function relist(){if(S.sec!=='tasks'||!$('.list'))return;const s=$('.scroll.list').scrollTop,v=V.tasks();$('.list').innerHTML=V.rows();$('.list').scrollTop=s;$('.side').outerHTML=v.side;$('.bar').outerHTML=v.main.match(/<div class="course bar">[\s\S]*?<\/button><\/div>/)[0];$('.insp').innerHTML=V.taskInsp();B.relink();L.scan()}
function finish(k){
  const t=task(k),row=at('task:'+k);if(!row)return;const was={s:t.s,st:t.st.map(s=>s[1])},freed=[];
  if(t.s==='done'){t.s='todo';t.st.forEach(s=>{s[1]=0});return flip(relist)}
  S.task=k;B.go(row);const d=$$('.stp i:not(.y)',row);let i=0;
  const land=()=>{
    t.s='done';t.st.forEach(s=>{s[1]=1});flip(relist);flick($('.tt',at('task:'+k)),{dur:260});
    TASKS.filter(x=>x.wait===k&&x.s==='blocked').forEach(x=>{freed.push([x,x.say]);after(420,()=>heal(x))});
    toast(`Finished ${esc(t.t)}`,()=>{t.s=was.s;t.st.forEach((s,i)=>{s[1]=was.st[i]});freed.forEach(([x,s])=>{x.s='blocked';x.say=s});flip(relist)})};
  const fill=()=>{if(i<d.length){d[i++].classList.add('y');after(A()?62:30,fill)}else after(90,land)};fill()}
/* what it was waiting for is done: the crack closes */
function heal(x){
  const e=at('task:'+x.k);if(!e||x.s!=='blocked')return;const s=new Sp(7,A()?15:24);s.t=0;
  const f=dt=>{const on=s.step(dt);e.style.setProperty('--gap',s.v.toFixed(2)+'px');if(!on){T.loops.delete(f);if(e.isConnected)nudge(e,2);after(160,()=>{x.s='prog';x.say=x.then||x.say;flip(relist);flick($('.tt',at('task:'+x.k)),{dur:260})})}return on};T.loops.add(f);wake()}
/* a new task is typed straight into the list */
function plant(keep){
  const e=$('.row.fresh');if(!e)return;const t=$('.tt',e).textContent.trim();document.activeElement.blur();
  if(keep&&t)add(t);else{const n=TASKS.find(shown);B.lift();e.remove();if(n&&!task(S.task))S.task=n.k;relist();B.go(at('task:'+S.task))}}
function add(t){const k='n'+TASKS.length;TASKS.splice(TASKS.findIndex(x=>x.s==='todo'),0,{k,t,s:'todo',due:'No date',g:S.grp==='all'?PROJECT:S.grp,d:'',say:`Added {just now} to {${S.grp==='all'?PROJECT:S.grp}}. It has no date yet.`,st:[],rel:[]});S.task=k;show();toast(`Added ${esc(t)}`)}

/* ---------------------------------------------------------------- agents
   An agent lays a stone for every step, then writes. While it writes the block is
   its cursor; when it stops, the block comes to you. */
const ING={Read:'Reading',Edited:'Editing',Ran:'Running'};
let job=null;
function talk(){
  const t=thread(S.thread),s=$('.talk');job=null;Pen.on($('.in'),$('.cmp .caret'),null,!$('.pick')&&t.s!=='run');if(t.s==='run')work(t);s.scrollTop=s.scrollHeight}
const wide=c=>{const x=wide.x||(wide.x=mk(1,1).getContext('2d')),m=wide.m||(wide.m={});if(!m[c]){x.font='400 15.500px CT';m[c]=x.measureText(c).width}return m[c]};
function work(t){
  const me=job={},turn=$('.turn:last-child'),u=t.turns[t.turns.length-1],re=$('.re',turn),c=document.createElement('span'),sc=$('.talk'),live=()=>job===me&&turn.isConnected;
  c.className='caret t pen';c.dataset.k='pen';c.innerHTML='<b></b>';let p=null,q=-1;
  const low=()=>{sc.scrollTop=sc.scrollHeight};
  const para=i=>{p=document.createElement('p');p.className='lit';p.innerHTML='<span></span><span></span>';p.append(c);re.append(p);q=i;L.scan()};
  let n=u.n||0,o=0;u.re.forEach((s,i)=>{if(i&&n<=o)return;para(i);p.firstChild.textContent=s.slice(0,Math.max(0,n-o));o+=s.length});o=u.re.slice(0,q).join('').length;
  const lay=()=>{
    if(!live())return;if(S.off)return after(400,lay);const d=(u.next||[])[0];if(!d)return after(160,write);
    $('.laid',turn).insertAdjacentHTML('beforeend',V.lay([ING[d[0]]||d[0],d[1]],1));const e=$('.laid',turn).lastElementChild,s=new Sp(-9,26);s.t=0;slide(e,'top',s);L.scan();low();
    after(d[3]||700,()=>{if(!live())return;u.next.shift();u.did.push(d);e.outerHTML=V.lay(d);const x=$('.laid',turn).lastElementChild;L.scan();nudge(x,1.600);lay()})};
  const write=()=>{
    if(!live())return;if(S.off)return after(400,write);const s=u.re[q];n=Math.min(o+s.length,n+(Math.random()<.12?1:rnd(2,6)|0));u.n=n;const m=n-o,E=A()?9:0;let a=m;
    if(m<s.length||E){a=Math.max(0,m-E);while(a>0&&s[a-1]!==' ')a--}
    const tail=s.slice(a,m);p.firstChild.textContent=s.slice(0,a);const g=p.children[1];g.innerHTML=tail.split(/( )/).map(w=>w===' '?' ':w?`<span class="lw">${[...w].map(x=>`<i class="l${E&&Math.random()<.62?' '+pick(['v1','v2','v3','v4']):''}" style="width:${wide(x).toFixed(2)}px">${esc(x)}</i>`).join('')}</span>`:'').join('');
    if(m>=s.length){p.firstChild.textContent=s;g.innerHTML='';p.append(c)}else(g.lastElementChild&&!tail.endsWith(' ')?g.lastElementChild:p).append(c);
    if(B.el===c){B.last=boxOf(c);L.cast()}low();
    if(m>=s.length){if(q+1<u.re.length){o+=s.length;after(260,()=>{if(live()){para(q+1);if(B.el===c)B.last=boxOf(c);low();after(120,write)}})}else after(420,rest);return}
    after(/[.,?]$/.test(tail)?120:34,write)};
  const rest=()=>{
    if(!live())return;job=null;t.s='ok';t.b='Finished just now';if(t.end)t.say=t.end;const mine=B.el===c||B.fly&&B.fly.to===c;if(mine)B.lift();c.remove();
    $('.thrs').innerHTML=V.threads();$('.insp').innerHTML=V.threadInsp();chrome();B.relink();L.scan();if(mine){Pen.hush=false;Pen.to(Pen.host);B.go(Pen.el)}};
  after(u.n?200:520,lay)}
function send(text){
  const t=thread(S.thread),v=(text||$('.in').textContent).trim();if(!v)return Pen.to(Pen.host);
  t.turns.push({ask:v,did:[],next:[['Edited',(t.did.find(x=>x[0]==='Edited')||t.did[0])[1],'9 added, 2 removed',900],['Ran','cargo xtask test','2 min 6 s',1300]],re:[t.ch?`Done. ${v==='Leave it open'?'The open project stays, and the shared one waits in the list with a mark on it':v==='Ask on the phone'?'The phone now asks before it leaves the project that is open':'Pairing now switches to the shared project, and the phone says which one it left'}. I added a test for each case.`:'Done, on the same branch. The checks pass, and I left a note in the test about why it works this way.']});
  t.ch=null;t.s='run';t.b='Working';t.say=`Working on {${t.br}}.`;t.end=`Finished {just now} on {${t.br}}. Ready for you to {review}.`;chrome();show(null,true);flick($('.turn:last-child h2'),{dur:240})}

/* ----------------------------------------------------------------- canvas
   Someone else is a grey block with a tail of its own. */
const Guest={
  start(){
    this.g=$('.guest');this.s=[0,1,2,3,4].map(i=>[new Sp(0,9.500-Math.abs(i-1)*1.100),new Sp(0,9.500-i*.8)]);this.i=0;clearTimeout(this.tm);
    const p=this.spot();this.s.forEach(([x,y])=>{x.set(p[0]);y.set(p[1])});this.draw();if(!S.off)this.tm=setTimeout(()=>this.type(),900)},
  spot(){const b=$('.board').getBoundingClientRect(),h=$('.hers').getBoundingClientRect();if(!this.i)return[h.left-b.left+2,h.top-b.top];
    const e=at('card:'+['','studio','project','third'][this.i]).getBoundingClientRect();return[e.left-b.left+e.width*[0,.62,.300,.780][this.i],e.top-b.top+e.height*[0,.78,.55,.68][this.i]]},
  type(){const h=$('.hers');if(!h||S.off)return;const full=', then revise the data dictionary.',n=h.previousSibling.data.length,base=by(CARDS,'next').p.length;
    if(n-base<full.length){h.previousSibling.data+=full[n-base];const p=this.spot();this.s.forEach(([x,y])=>{x.set(p[0]);y.set(p[1])});this.draw();this.tm=setTimeout(()=>this.type(),rnd(45,150))}
    else this.tm=setTimeout(()=>this.roam(),1500)},
  roam(){if(!this.g.isConnected||S.off)return;this.i=(this.i+1)%4;wake();this.tm=setTimeout(()=>this.roam(),rnd(1900,3600))},
  tick(dt){if(!this.g||!this.g.isConnected||S.off)return false;const p=this.spot();let on=false;for(const[x,y]of this.s){x.t=p[0];y.t=p[1];if(x.step(dt))on=true;if(y.step(dt))on=true}if(on)this.draw();return on},
  draw(){[...this.g.children].forEach((e,i)=>{const[x,y]=this.s[Math.min(i,4)];e.style.left=(x.v+(i<5?0:18)).toFixed(1)+'px';e.style.top=(y.v+(i<5?i*4:-1)).toFixed(1)+'px'})}
};
T.loops.add(dt=>Guest.tick(dt));

/* ------------------------------------------------------------ connection */
function offline(v){
  S.off=v;win.classList.toggle('off',v);clearTimeout(Guest.tm);const k=$('.there');if(k)k.textContent=v?'Maya was here a moment ago':'Maya is here';
  chrome();$$('#body .act').forEach(e=>{e.classList.toggle('run',!v);e.removeAttribute('style')});B.relink();L.scan();B.blink(v?14:6);
  $$('#top .st').forEach((e,i)=>after(i*22,()=>shake(e,v?8:4,v?6:2)));if(v)$$('#top .tab>span:first-child').forEach((e,i)=>flick(e,{dur:300,delay:i*30}));
  if(!v&&$('.guest'))Guest.tm=setTimeout(()=>Guest.roam(),900);if(!v)toast('Back online. Everything is in sync.');else back(500)}

/* ---------------------------------------------------------------- launch
   The fortress is built in the dark, goes to its place, and its light finds the wall. */
let booting=null;
/* nobody has to wait for it: any key or click ends it at once */
function skip(){if(!win.classList.contains('boot'))return;cancel(booting);win.classList.remove('boot');B.put(K.cv);L.k=L.on();L.cast()}
function launch(){
  if(Find.on)Find.close(true);job=null;T.timers=[];moving.clear();chrome();S.sec='library';S.lib='home';S.coll='';B.drop();render();$$('#top .tab').forEach(b=>b.classList.toggle('on',b.dataset.go==='tab:library'));K.lit=false;
  const W=win.clientWidth,H=win.clientHeight,h=Math.min(H*.5,430),w=h*FW/FH,box={x:(W-w)/2,y:(H-h*FOOT)/2-14,w,h,foot:(H-h*FOOT)/2-14+h*FOOT},k=A();win.classList.add('boot');L.k=0;
  const D=DPR(),art=mk(w*D,h*FOOT*D),ax=art.getContext('2d');ax.scale(D,D);drawFort(ax,0,0,w,'#fff');const spot={fort:box,art:{cv:art,ox:0,oy:0,...box}};B.fly={to:null,t:0,tiles:K.q.map(q=>{const r=inFort(box,q.raw),m=(r[0]+r[1])/2,d=(noise(q.raw.i*7+3)<.5?-1:1)*rnd(40,k?380:0)*(k||0);return tile(q,k?[r[0]+d,r[1]+d*1.300,r[2],r[3]]:[m,m,r[2],r[3]])})};
  B.goal={r:[0,0,0,0]};B.fly.to=spot;for(const t of B.fly.tiles){const s=k?rnd(9,30):16;t.x0.w=s;t.x1.w=s*rnd(.8,1.2);t.y0.w=t.y1.w=40}
  B.fly.then=()=>booting=after(k?300:120,()=>{
    win.classList.remove('boot');const src=[K.geo().x+K.geo().w/2,K.geo().foot],s=$$('#win .st,.sky .say,.keep');B.go(K.cv);
    s.forEach(e=>{const b=boxOf(e),d=e.matches('.keep')?0:Math.hypot(b.x+b.w/2-src[0],(b.y+b.h/2-src[1])*1.200);e.style.opacity=e.matches('.keep')?1:0;[.25,.6,1].forEach((o,i)=>after(130+d*.34+i*46+rnd(24),()=>{e.style.opacity=o===1?'':o}))});
    const l=new Sp(0,7);l.t=100;const f=dt=>{const on=l.step(dt);L.k=l.v/100*L.on();L.cast();if(!on)T.loops.delete(f);return on};T.loops.add(f);after(260,()=>settle($$('.wall .note,#top .st')));wake()});
  wake()}

/* ---------------------------------------------------- everything you can do */
const ACT={
  find:()=>Find.open(),sync:()=>offline(!S.off),finish,
  new(){
    if($('.row.fresh'))return;if(S.sec!=='tasks'||S.flt!=='all'){S.sec='tasks';S.flt='all';show(null,true);cancel(B.next)}
    let g=$('.gh[data-g=todo]');if(!g){$('.list').insertAdjacentHTML('beforeend',`<div class="gh" data-g="todo"><span>To do</span></div><div class="rows"></div>`);g=$('.gh[data-g=todo]')}
    flip(()=>g.nextElementSibling.insertAdjacentHTML('afterbegin',`<div class="row st fresh">${mark('todo')}<span class="tt" contenteditable="plaintext-only" spellcheck="false" data-ph="What needs doing?"></span><span class="caret t" data-k="caret"><b></b></span><span class="nx"></span><span class="n">Enter to add</span></div>`));
    const r=$('.row.fresh');r.scrollIntoView({block:'nearest'});L.scan();B.lift();Pen.on($('.tt',r),$('.caret',r));Pen.hush=false;B.go(Pen.el)},
  newev(){const k='e'+EVENTS.length;EVENTS.push({k,d:4,a:13,b:14,t:'New event',say:'Tomorrow from {13:00} to {14:00}. Just you.',rel:[]});S.event=k;S.sec='calendar';show(null,true);flick($('.h',at('event:'+k)))},
  step(i){const t=task(S.task),s=t.st[i];s[1]=s[1]?0:1;const r=at('task:'+S.task);$('.insp').innerHTML=V.taskInsp();if(r){$('.stp',r).innerHTML=t.st.map(x=>`<i class="${x[1]?'y':''}"></i>`).join('');$('.ck',r).innerHTML=mark(t.s,part_(t));const nx=t.st.find(x=>!x[1]);$('.nx',r).textContent=nx?nx[0]:'';flick($('.nx',r),{dur:200})}B.relink();L.scan();if(t.st.every(x=>x[1])&&t.s!=='done')after(260,()=>finish(t.k))},
  pick(i){send(thread(S.thread).ch[i])},send:()=>send(),
  toc(i){const h=$$('.prose h2')[i],p=$('.paper');scrollTo_(p,h.offsetTop+$('.sheet').offsetTop-40);after(60,()=>{B.lift();Pen.to(h);B.go(Pen.el)})},
  tool(k){$$('.bar .sq').forEach(e=>e.classList.toggle('on',e.dataset.k==='tool:'+k));L.scan();back()}
};

/* ---------------------------------------------- what never quite holds still */
let cut=0;
setInterval(()=>{const k=A();cut++;$$('.act.run').forEach((a,n)=>{if(!k)return a.removeAttribute('style');const c=(cut+n*2)%6,o=c>3;a.style.cssText=`--y:${o?11:2+c*2};--x:${o?0:(pick([-1,1])*rnd(1,2.300)*Math.min(1.300,k)).toFixed(1)};--z:${o?2.500:0}px`})},105);
(function idle(){setTimeout(()=>{
  if(A()&&!document.hidden&&!B.fly){
    const l=[];const d=$('.late .due');if(d)l.push(()=>shake(d,5,2.600));const g=$('.gone');if(g)l.push(()=>{let n=0;const f=()=>{g.jig=n<5?Array.from({length:40},()=>Math.random()<.4?rnd(-4,4)*A():0):null;dusk();if(n++<5)after(50,f)};f()});
    if(B.el===K.cv&&K.cv&&open_().some(t=>t.late))l.push(()=>K.slip());if(S.off)l.push(()=>B.blink(rnd(3,8)|0));if(l.length)pick(l)()}
  idle()},rnd(2400,5600)/(S.off?2:1))})();
addEventListener('blur',()=>{win.classList.add('away');L.k=L.on();K.draw();L.cast()});addEventListener('focus',()=>{win.classList.remove('away');L.k=L.on();K.draw();L.cast()});

/* ------------------------------------------------- prototype strip, start */
function strip(){
  $('#strip').innerHTML=`<span class="lab">Castle, brick mockup</span><button data-p="launch">Launch</button><button data-p="finish">Finish a task</button><button data-p="agent">Agent replies</button><button data-p="off">${S.off?'Reconnect':'Lose connection'}</button><button data-p="find">Search</button><span class="sp"></span><span class="lab">Glitch</span><div class="seg" role="radiogroup" aria-label="Glitch">${['Off','Low','Medium','High'].map((x,i)=>`<button role="radio" aria-checked="${S.amt===i}" data-p="amt:${i}">${x}</button>`).join('')}</div>`}
$('#strip').addEventListener('click',e=>{
  const b=e.target.closest('button');if(!b)return;const[p,v]=b.dataset.p.split(':');if(p!=='amt')skip();
  if(p==='launch')launch();if(p==='find')Find.on?Find.close():Find.open();if(p==='off')offline(!S.off);
  if(p==='amt'){S.amt=+v;dusk()}
  if(p==='finish'){const t=task('model').s!=='done'?task('model'):open_()[0];if(!t)return;S.flt=S.grp='all';const same=S.sec==='tasks';S.task=t.k;if(!same){S.sec='tasks';show()}else{details();B.go(at('task:'+t.k))}after(same?260:560,()=>finish(t.k))}
  if(p==='agent'){const t=thread('cursors');t.s='run';t.b='Working for 4 minutes';t.turns=[{ask:t.ask,did:t.did.slice(0,2),next:[...t.did.slice(2).map((d,i)=>[...d,900+i*300])],re:t.re}];S.thread='cursors';S.sec='agents';chrome();show()}
  strip()});
let rz=0;addEventListener('resize',()=>{cancelAnimationFrame(rz);rz=requestAnimationFrame(()=>{const e=B.el||B.fly&&B.fly.to;B.size();const k=$('.keep');if(k){K.mount(k);if(e===K.cv)K.lit=true;K.draw()}web();board_();dusk();if(Pen.host&&Pen.host.isConnected)Pen.set();if(e&&e.isConnected)B.put(e);L.scan()})});
const board_=()=>{if($('.board'))board()};

/* photos are decoded and letters drawn once before anything moves, so the first trip is as smooth as the tenth */
const GREY={},SIZE={};
async function warm(){
  const keep=warm.keep=[];
  await Promise.all(Object.keys(PHOTO).map(async k=>{
    const[h,b]=PHOTO[k].split(','),d=Uint8Array.from(atob(b),c=>c.charCodeAt(0)),i=new Image();i.src=PHOTO[k]=URL.createObjectURL(new Blob([d],{type:/:(.*?);/.exec(h)[1]}));await i.decode();SIZE[k]=i.naturalWidth+'/'+i.naturalHeight;
    const c=mk(i.naturalWidth,i.naturalHeight),x=c.getContext('2d',{willReadFrequently:true});x.drawImage(i,0,0);const m=x.getImageData(0,0,c.width,c.height),p=m.data;
    for(let n=0;n<p.length;n+=4)p[n]=p[n+1]=p[n+2]=clamp((.213*p[n]+.715*p[n+1]+.072*p[n+2]-128)*1.050+128,0,255);
    x.putImageData(m,0,0);const g=new Image();g.src=GREY[k]=URL.createObjectURL(await new Promise(r=>c.toBlob(r,'image/jpeg',.9)));await g.decode();keep.push(i,g)}));
  const all='ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.,:;?!()-–—‘’“”…',e=document.createElement('div');e.style.cssText='position:fixed;left:0;top:0;z-index:-1;opacity:.01;white-space:nowrap';
  e.innerHTML=['12.5px CT','500 12.5px CT','13px CT','13.5px CT','500 13.5px CT','600 13.5px CT','500 14px CT','14px CT','15.5px CT','16px CT','italic 16px CT','600 15px CH','600 19px CH','600 20px CH','600 21px CH','700 34px CD','12px CC','11.5px CC',...[13.5,20,21,34].flatMap(s=>[1,2,3,4].map(n=>s+'px CV'+n))].map(f=>`<p style="font:${f}">${all}</p>`).join('');
  document.body.append(e);
  /* one copy of each photo stays on the page, behind the window, at the size notes show it */
  const box=document.createElement('div');box.style.cssText='position:fixed;left:60px;top:60px;width:660px;height:440px;overflow:hidden;z-index:-1';for(const i of keep){i.style.cssText='position:absolute;inset:0;width:660px';i.alt='';box.append(i)}box.setAttribute('aria-hidden','true');document.body.append(box);
  await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));await new Promise(r=>setTimeout(r,30));e.remove()}

(async()=>{
  await Promise.all(['400 13px CT','500 13px CT','600 13px CT','600 20px CH','700 30px CD','13px CV1','13px CV2','13px CV3','13px CV4','13px CC'].map(f=>document.fonts.load(f,'Ań')));
  await warm().catch(()=>0);
  if(calm.matches)S.amt=0;const h=location.hash.slice(1);if(h==='still')S.amt=0;else if(V[h])S.sec=h;else if(/^note:/.test(h)){S.lib='note';S.note=h.slice(5)}
  strip();chrome();B.size();const v=render();Pen.hush=false;B.put(v.at());L.scan();window.ready=1;if(!h)launch()})();
