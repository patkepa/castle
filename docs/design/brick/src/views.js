/* ---------------------------------------------------------------- drawings */
const svg=(w,h,s,c='')=>`<svg class="${c}" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true">${s}</svg>`;
/* solid shapes, no outlines: cut from the same stone as everything else */
const G={
  find:'<path fill-rule="evenodd" d="M7 1.500a5.500 5.500 0 0 1 4.400 8.800l3.100 3.100-1.500 1.500-3.100-3.100A5.500 5.500 0 1 1 7 1.500zm0 2.200a3.300 3.300 0 1 0 0 6.600 3.300 3.300 0 0 0 0-6.600z"/>',
  left:'<path d="M10.200 2.800 5 8l5.200 5.200-1.500 1.500L2 8l6.700-6.700z"/>',
  right:'<path d="M5.800 2.800 11 8l-5.200 5.200 1.500 1.500L14 8 7.300 1.300z"/>',
  send:'<path d="M8 1.800 14.200 8l-1.600 1.600-3.500-3.500V14H6.900V6.100L3.400 9.600 1.800 8z"/>',
  select:'<path d="M3 1.300 13.600 8.500l-4.900.8-2.500 4.500z"/>',
  sheet:'<path d="M2 2h12v7.500L9.500 14H2z"/>',
  text:'<path d="M2.200 2.300h11.600v3.500h-2.100V4.400H9.100v7.300h1.700v2.100H5.200v-2.100h1.700V4.400H4.300v1.400H2.200z"/>',
  draw:'<path d="m11.400 1.600 3 3-9.300 9.300-3.700.7.700-3.700z"/>',
  link:'<path d="M1.500 1.500h5.200v5.200H5.200v2.200h2.100V7.300h7.200v7.200H7.300v-3.400H3V6.700H1.500z"/>'
};
const ic=(n,c='')=>`<svg class="ic ${c}" width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">${G[n]}</svg>`;
const CMD='<svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.200" aria-hidden="true"><path d="M4 4h4v4H4zM4 4V2.500A1.500 1.500 0 1 0 2.500 4H4M8 4h1.500A1.500 1.500 0 1 0 8 2.500V4M8 8v1.500A1.500 1.500 0 1 0 9.500 8H8M4 8H2.500A1.500 1.500 0 1 0 4 9.500V8"/></svg>';
/* a task's block: empty, part filled, cracked, or whole */
function mark(s,p=0){
  const f=s==='done'?'<rect width="14" height="14" rx="4" fill="currentColor"/><path d="m4 7.200 2.100 2.100L10 5.200" fill="none" stroke="var(--tick,#141414)" stroke-width="1.700"/>'
    :s==='blocked'?'<path d="M4 0h4.600L5.200 14H4a4 4 0 0 1-4-4V4a4 4 0 0 1 4-4zM10.700 0A4 4 0 0 1 14 4v6a4 4 0 0 1-4 4H7.300z" fill="currentColor"/>'
    :`<rect x=".8" y=".8" width="12.400" height="12.400" rx="3.300" fill="none" stroke="currentColor" stroke-width="1.600"/>${p?`<rect x="3" y="${(11-8*p).toFixed(1)}" width="8" height="${(8*p).toFixed(1)}" rx="1.200" fill="currentColor"/>`:''}`;
  return svg(14,14,f,'mk')}
/* a small block: whole when settled; while something is going on a cut keeps running through it */
const act=run=>`<span class="act${run?' run':''}"><i></i><i></i></span>`;

/* ----------------------------------------------------------------- helpers */
/* a photo is grey until the block is on it */
const pic=k=>`<span class="pic"><i style="background-image:url(${GREY[k]||PHOTO[k]})"></i><i class="col" style="background-image:url(${PHOTO[k]})"></i></span>`;
const esc=s=>s.replace(/&/g,'&amp;').replace(/</g,'&lt;');
const say=(s,p='')=>s.replace(/\{([^}>]+)(?:>([^}]+))?\}([.,]?)/g,(_,t,w,z)=>`<span class="nb"><button class="ph t" data-k="${p}${t}"${w?` data-go="${w}"`:''}><span>${t}</span></button>${z}</span>`);
const by=(l,k)=>l.find(x=>x.k===k),task=k=>by(TASKS,k),note=k=>by(NOTES,k),thread=k=>by(THREADS,k),event_=k=>by(EVENTS,k),person=k=>PEOPLE.find(p=>p[0]===k);
const part_=t=>t.st.length?t.st.filter(s=>s[1]).length/t.st.length:0,open_=()=>TASKS.filter(t=>t.s!=='done');
const sr=(k,label,n='',on=false,go=k)=>`<button class="sr t${on?' on':''}" data-k="${k}" data-go="${go}"><span>${label}</span><span class="n num">${n}</span></button>`;
const name={note:k=>note(k)&&note(k).t,task:k=>esc(task(k).t),person:k=>person(k)[1],event:k=>event_(k).t};
const kind={note:k=>note(k).c,task:k=>STATES[task(k).s],person:k=>person(k)[2],event:()=>'Event'};
const rel=w=>{const[a,b]=w.split(':');return name[a]&&name[a](b)?`<button class="rel t" data-k="rel:${w}" data-go="${w}"><span>${name[a](b)}</span><span class="n">${kind[a](b)}</span></button>`:''};
const list_=(h,l)=>l.length?`<h4>${h}</h4>${l.map(rel).join('')}`:'';
const hm=h=>`${h|0}:${String(Math.round(h%1*60)).padStart(2,'0')}`;
const when=w=>/^\d\d:/.test(w)?`today at ${w}`:w==='Yesterday'?'yesterday':`on ${w}`;
/* the element for a key, looking at the open section first */
const box_=(x,y,w,h)=>`left:calc(${x}px*var(--k));top:calc(${y}px*var(--k));width:calc(${w}px*var(--k));height:calc(${h}px*var(--k))`;
const at=k=>$$('#body .t[data-k]').find(e=>e.dataset.k===k)||$$('#win .t[data-k]').find(e=>e.dataset.k===k);

/* ---------------------------------------------------------------- sections */
const V={
  library(){return S.lib==='note'?V.note():V.home()},
  side(){
    const c=['Personal','Wiki','Journal','Notes','Playlists','Projects'],n=x=>NOTES.filter(k=>k.c===x).length;
    return`<nav class="side st">${sr('home','Home','',S.lib==='home'&&!S.coll)}<h4>Collections</h4>${c.map(x=>sr('coll:'+x,x,n(x),S.lib==='home'&&S.coll===x)).join('')}<h4>Pinned</h4>${['design','welcome','atlas'].map(k=>sr('pin:'+k,note(k).t,'',S.lib==='note'&&S.note===k,'note:'+k)).join('')}</nav>`},
  hello(){
    if(S.coll){const l=NOTES.filter(n=>n.c===S.coll);return`${l.length} ${l.length===1?'note':'notes'} in ${S.coll}. The newest is {${l[0].t}>note:${l[0].k}}, from ${/^\d\d:/.test(l[0].when)?'today':l[0].when}.`}
    const late=TASKS.find(t=>t.late&&t.s!=='done'),wait=THREADS.find(t=>t.s==='wait'),a=late&&`{${late.t}>task:${late.k}} is a day late`,b=wait&&`{${late?'an':'An'} agent>thread:${wait.k}} is waiting for you`;
    return`It’s Thursday afternoon. {Research roundtable>event:round} starts in 39 minutes. ${a&&b?a+', and '+b:a||b||'Nothing else needs you'}.`},
  home(){
    const list=S.coll?NOTES.filter(n=>n.c===S.coll):NOTES,plan=S.coll?[[1,3],[2,3],[3,4]]:[[1,3],[2,4],[3,5],[4,6],[5,6]];let i=0;
    const grow=(n,c)=>(c===1?[1.250,1.500,1.050][list.indexOf(n)%3]:Math.sqrt(n.t.length+8)).toFixed(2);
    const wall=plan.map(([c,m])=>{const r=list.slice(i,i+=m);return r.length?`<div class="course c${c}">${r.map(n=>{const p=n.img&&c<3;return`<button class="note st t${p?' pics':''}" style="flex-grow:${grow(n,c)}" data-k="note:${n.k}" data-go="note:${n.k}">${p?pic(n.img):''}<span class="h">${n.t}</span>${c===1||c===2&&!p?`<span class="x">${esc(n.ex)}</span>`:''}<span class="m">${n.when}</span></button>`}).join('')}</div>`:''}).join('');
    return{side:V.side(),main:`<main class="main home"><section class="sky"><canvas class="keep"></canvas><p class="say">${say(V.hello(),'say:')}</p></section><section class="wall">${wall}</section></main>`,
      mount(){K.mount($('.keep'))},at:()=>S.coll?at('coll:'+S.coll):K.cv}},

  note(){
    const n=note(S.note),heads=[...n.html.matchAll(/<h2>(.*?)<\/h2>/g)].map(m=>m[1].replace(/<[^>]+>/g,'')),back=NOTES.filter(x=>x.links.includes('note:'+n.k)).map(x=>'note:'+x.k);
    const tags=n.tags.slice(0,3).map(t=>`{${t}}`).join(' and ').replace(/ and (?=.* and )/,', ');
    return{side:V.side(),
      main:`<main class="main"><article class="paper st scroll"><div class="sheet"><div class="prose" contenteditable="true" spellcheck="false"><h1>${n.t}</h1><p class="say" contenteditable="false">${say(`Edited ${when(n.when)} in {${n.c}>coll:${n.c}}. ${n.w} words${tags?', tagged '+tags:''}.`,'say:')}</p>${n.html}</div><span class="caret t" data-k="caret"><b></b></span></div></article></main>`,
      insp:`<aside class="insp st slim">${heads.length>1?`<h4>On this page</h4>${heads.map((h,i)=>`<button class="rel toc t" data-k="toc:${i}" data-act="toc:${i}"><span>${h}</span></button>`).join('')}`:''}${list_('Links to',n.links.filter(l=>/^(note|task|person):/.test(l)))}${list_('Linked from',back)}</aside>`,
      mount(){$$('.prose figure').forEach(f=>{const k=f.dataset.img;f.style.aspectRatio=SIZE[k]||'3/2';after(230,()=>{f.innerHTML=`<img src="${PHOTO[k]}" alt="">`})});$$('.prose>:not(.say):not(figure):not(ul):not(ol),.prose li').forEach(e=>e.classList.add('lit'));Pen.on($('.prose'),$('.caret'),$('.prose>p:not(.say)'));toc()},
      at:()=>Pen.el}},

  tasks(){
    const o=open_(),n=s=>TASKS.filter(t=>t.s===s).length;
    const chip=(k,l,c='')=>`<button class="st t${S.flt===k?' on':''}" data-k="flt:${k}" data-go="flt:${k}"><span>${l}</span>${c!==''?`<span class="n num">${c}</span>`:''}</button>`;
    return{side:`<nav class="side st">${sr('grp:all','All tasks',o.length,S.grp==='all')}<h4>Projects</h4>${[PROJECT,'Mobile Story Booth','Listening Garden'].map(p=>sr('grp:'+p,p,o.filter(t=>t.g===p).length||'',S.grp===p)).join('')}</nav>`,
      main:`<main class="main"><div class="course bar">${chip('all','All')}${chip('prog','In progress',n('prog'))}${chip('blocked','Waiting',n('blocked'))}${chip('todo','To do',n('todo'))}<div class="st fill"></div><button class="st t do" data-k="new" data-act="new"><span>New task</span><span class="n">N</span></button></div><div class="list scroll">${V.rows()}</div></main>`,
      insp:`<aside class="insp st">${V.taskInsp()}</aside>`,at:()=>at('task:'+S.task)||$('.row')||at('flt:'+S.flt)}},
  rows(){
    const l=TASKS.filter(t=>(S.flt==='all'||t.s===S.flt)&&(S.grp==='all'||t.g===S.grp));
    return['prog','blocked','todo','done'].map(s=>{const r=l.filter(t=>t.s===s);return r.length?`<div class="gh" data-g="${s}"><span>${STATES[s]}</span><span class="n num">${r.length}</span></div><div class="rows">${r.map((t,i)=>{const nx=t.st.find(x=>!x[1]);return`<div class="row st t ${t.s}${t.late&&t.s!=='done'?' late':''}" data-k="task:${t.k}" data-go="task:${t.k}" role="button"${t.s==='blocked'?` style="--cx:calc(100% - ${i%2?256:214}px);--an:${i%2?77:102}deg"`:''}><button class="ck" data-act="finish:${t.k}" aria-label="Finish ${esc(t.t)}">${mark(t.s,part_(t))}</button><span class="tt">${esc(t.t)}</span><span class="nx">${nx&&t.s!=='done'?nx[0]:''}</span><span class="stp">${t.st.map(x=>`<i class="${x[1]?'y':''}"></i>`).join('')}</span><span class="due num"><span>${t.due}</span></span></div>`}).join('')}</div>`:''}).join('')||'<p class="say none">Nothing here right now.</p>'},
  taskInsp(){const t=task(S.task);return`<h2>${esc(t.t)}</h2>${t.d?`<p class="d">${t.d}</p>`:''}<p class="say">${say(t.say,'p:')}</p>${t.st.length?`<h4><span>Steps</span><span class="num">${t.st.filter(s=>s[1]).length} of ${t.st.length}</span></h4>${t.st.map((s,i)=>`<button class="stepr t${s[1]?' y':''}" data-k="step:${i}" data-act="step:${i}">${mark(s[1]?'done':'todo')}<span>${s[0]}</span></button>`).join('')}`:''}${list_('Related',t.rel)}`},

  people(){
    const n=g=>PEOPLE.filter(p=>p[2]===g).length;
    return{side:`<nav class="side st">${sr('ppl:all','Everyone',PEOPLE.length,S.ppl==='all')}<h4>Groups</h4>${PLOT.map(g=>sr('ppl:'+g,g,n(g),S.ppl===g)).join('')}</nav>`,
      main:`<main class="main"><div class="field"><svg class="wires" aria-hidden="true"></svg>${PEOPLE.map(([k,t,g])=>`<button class="who st t${S.ppl!=='all'&&g!==S.ppl?' off':''}" data-k="person:${k}" data-go="person:${k}"><span>${t}</span>${k==='maya'?act(!S.off):''}</button>`).join('')}</div></main>`,
      insp:`<aside class="insp st">${V.personInsp()}</aside>`,mount:web,at:()=>at('person:'+S.person)}},
  personInsp(){
    const[k,t,,s]=person(S.person),w='person:'+k,near=EDGES.filter(e=>e[0]===k||e[1]===k).map(e=>'person:'+(e[0]===k?e[1]:e[0]));
    return`<h2>${t}</h2><p class="say">${say(s,'p:')}</p>${list_('On it',TASKS.filter(x=>x.s!=='done'&&x.say.includes(w)).map(x=>'task:'+x.k))}${list_('Knows',near)}${list_('In notes',NOTES.filter(n=>n.links.includes(w)).map(n=>'note:'+n.k))}`},

  calendar(){
    const N=[31,1,2,3,4,5,6],D=['Mon','Tue','Wed','Thu','Fri','Sat','Sun'],H0=8,H1=20,pc=h=>((h-H0)/(H1-H0)*100).toFixed(3)+'%',busy={10:1,18:1,24:1};
    const mini=['M','T','W','T','F','S','S'].map(x=>`<i>${x}</i>`).join(''),weeks=[0,1,2,3,4].map(w=>`<div class="wk${w?'':' cur'}">${[0,1,2,3,4,5,6].map(d=>{const v=w*7+d,m=v<1?31:v>30?v-30:v,o=v<1||v>30;return`<span class="num${o?' o':''}${v===3?' td':''}${busy[v]&&!o?' b':''}">${m}</span>`}).join('')}</div>`).join('');
    const ev=e=>{const past=e.d<3||e.d===3&&e.b<=NOW;return`<button class="ev st t${e.free?' free':''}${past?' past':''}${e.b-e.a<1?' sm':''}" data-k="event:${e.k}" data-go="event:${e.k}" style="top:${pc(e.a)};height:calc(${((e.b-e.a)/(H1-H0)*100).toFixed(3)}% - 3px)"><span class="h">${e.t}</span><span class="m num">${hm(e.a)}</span></button>`};
    const due=([,h,k])=>`<button class="ev due1 st t" data-k="due:${k}" data-go="task:${k}" style="top:${pc(h)}">${mark(task(k).s,part_(task(k)))}<span class="h">${task(k).t}</span></button>`;
    return{side:`<nav class="side st"><div class="month"><h3>September</h3><div class="mh">${mini}</div>${weeks}</div><div class="evi">${V.eventInsp()}</div></nav>`,
      main:`<main class="main"><div class="course bar"><button class="st t sq" data-k="prev" aria-label="Previous week">${ic('left')}</button><button class="st t sq" data-k="nxt" aria-label="Next week">${ic('right')}</button><div class="st fill cap"><span>31 August to 6 September</span></div>${['Day','Week','Month'].map(x=>`<button class="st t${x==='Week'?' on':''}" data-k="span:${x}"><span>${x}</span></button>`).join('')}<button class="st t do" data-k="newev" data-act="newev"><span>New event</span></button></div>
        <div class="week"><div class="hours">${[9,10,11,12,13,14,15,16,17,18,19].map(h=>Math.abs(h-NOW)<.45?'':`<span class="num${h<NOW?' p':''}" style="top:${pc(h)}">${h}</span>`).join('')}<b class="num" style="top:${pc(NOW)}">${hm(NOW)}</b><em class="num"></em></div>${D.map((x,d)=>`<div class="day st${d<3?' past':d===3?' now':d>4?' we':''}" data-d="${d}">${d===3?`<i class="gone"></i>`:''}<div class="dh"><span>${x}</span><span class="num">${N[d]}</span></div><div class="slot">${EVENTS.filter(e=>e.d===d).map(ev).join('')}${DUE.filter(e=>e[0]===d).map(due).join('')}</div></div>`).join('')}<i class="rule"></i></div></main>`,
      mount:dusk,at:()=>at('event:'+S.event)}},
  eventInsp(){const e=event_(S.event);return`<h2>${e.t}</h2><p class="say">${say(e.say,'p:')}</p>${e.x?`<p class="d">${e.x}</p>`:''}${list_('Related',e.rel)}`},

  canvas(){
    const card=c=>{const n=c.note&&note(c.note);return`<div class="card st t${c.pic?' pics':''}" data-k="card:${c.k}" data-go="card:${c.k}" role="button" style="${box_(c.x,c.y,c.w,c.h)};--n:${Math.floor((c.h-52)/19)}">${c.pic?pic(n.img):''}<span class="h">${n?n.t:c.t}</span><span class="x">${n?esc(n.ex):c.p}${c.live?'<u class="hers"></u>':''}</span></div>`};
    return{side:`<nav class="side st"><h4>Canvases</h4>${sr('board:map','Atlas project map','',true)}${sr('board:untitled','Untitled')}</nav>`,
      main:`<main class="main"><div class="course bar">${[['select','Select'],['sheet','Card'],['text','Text'],['draw','Draw'],['link','Connect']].map(([i,t],n)=>`<button class="st t sq${n?'':' on'}" data-k="tool:${i}" data-act="tool:${i}" aria-label="${t}" title="${t}">${ic(i)}</button>`).join('')}<div class="st fill cap"><span class="there">${S.off?'Maya was here a moment ago':'Maya is here'}</span></div><button class="st t" data-k="zoom"><span class="num zm">100%</span></button></div>
        <div class="board"><div class="map">${SLABS.map(([x,y,w,h,t])=>`<div class="slab" style="${box_(x,y,w,h)}"><span>${t}</span></div>`).join('')}<svg class="wires" viewBox="0 0 1140 650" aria-hidden="true"></svg>${CARDS.map(card).join('')}</div><div class="guest"><i></i><i></i><i></i><i></i><i></i><span>Maya</span></div></div></main>`,
      mount:board,at:()=>at('card:'+S.card)}},

  agents(){
    const t=thread(S.thread),turns=t.turns||(t.turns=[{ask:t.ask,did:t.did,re:t.re}]);
    return{side:`<nav class="side st thrs">${V.threads()}</nav>`,
      main:`<main class="main"><div class="talk scroll"><div class="col">${turns.map((u,i)=>V.turn(u,t,i===turns.length-1)).join('')}</div></div><div class="cmp st"><div class="in" contenteditable="plaintext-only" spellcheck="false" data-ph="${t.s==='wait'?'Or tell it something else':'Ask for a change'}"></div><span class="caret t" data-k="caret"><b></b></span><button class="snd" data-act="send" aria-label="Send">${ic('send')}</button></div></main>`,
      insp:`<aside class="insp st wide">${V.threadInsp()}</aside>`,mount(){talk()},
      at:()=>$('.pick')||(t.s==='run'&&$('.caret.pen'))||Pen.el}},
  threads(){return[['run','Running'],['wait','Waiting for you'],['ok','Finished']].map(([s,h])=>{const l=THREADS.filter(t=>t.s===s);return l.length?`<h4>${h}</h4>${l.map(t=>`<button class="thr t${t.k===S.thread?' on':''}" data-k="thread:${t.k}" data-go="thread:${t.k}"><span class="a">${t.t}</span><span class="b"><span>${t.b}</span>${s==='run'?act(!S.off):''}</span></button>`).join('')}`:''}).join('')},
  lay:([v,o,x],run)=>`<div class="lay st"><span class="v">${v}</span><span class="o">${o}</span>${run?act(1):`<span class="n num">${x||''}</span>`}</div>`,
  turn:(u,t,last)=>`<section class="turn"><h2>${esc(u.ask)}</h2><div class="laid">${u.did.map(d=>V.lay(d)).join('')}</div><div class="re">${last&&t.s==='run'?'':u.re.map(p=>`<p class="lit">${p}</p>`).join('')}</div>${last&&t.ch?`<div class="course picks">${t.ch.map((c,i)=>`<button class="pick st t" data-k="pick:${i}" data-act="pick:${i}"><span>${c}</span></button>`).join('')}</div>`:''}</section>`,
  threadInsp(){const t=thread(S.thread),d=t.k==='cursors'?`<div class="diff"><h4><span>cursor.rs</span></h4>${DIFF.map(([k,n,s])=>k==='gap'?'<i></i>':`<div class="${k==='+'?'a':k==='-'?'r':''}"><span class="num">${n}</span><code>${esc(s)}</code></div>`).join('')}</div>`:'';
    return`<h2>${t.t}</h2><p class="say">${say(t.say,'p:')}</p>${d||(t.did.some(x=>x[0]==='Edited')?`<h4>Changed</h4>${t.did.filter(x=>x[0]==='Edited').map(x=>`<div class="rel"><span>${x[1]}</span><span class="n">${x[2]}</span></div>`).join('')}`:'')}`}
};

/* --------------------------------------------- things laid out by measuring */
/* people: names are stones, and the lines between them stop short of the stone */
function web(){
  const f=$('.field');if(!f)return;const W=f.clientWidth,H=f.clientHeight,kx=Math.min(1.650,(W-190)/560),ky=Math.min(1.700,(H-90)/450);
  const q=PEOPLE.map(p=>{const e=at('person:'+p[0]);if(!p.xy)p.xy=[p[4]-12,p[5]-24];return{e,set:p.set,x:W/2+p.xy[0]*kx,y:H/2+p.xy[1]*ky,w:e.offsetWidth/2+6,h:e.offsetHeight/2+6}});
  for(let n=0;n<40;n++)for(const a of q)for(const b of q)if(a!==b){const ox=a.w+b.w-Math.abs(a.x-b.x),oy=a.h+b.h-Math.abs(a.y-b.y);if(ox>0&&oy>0){const k=ox<oy*1.500?'x':'y',s=(k==='x'?ox:oy)/4*(a[k]<b[k]?-1:1);if(!a.set)a[k]+=s;if(!b.set)b[k]-=s}}
  q.forEach(a=>{a.e.style.left=Math.round(a.x-a.w+6)+'px';a.e.style.top=Math.round(a.y-a.h+6)+'px'});
  f.k=[kx,ky];wires()}
function wires(){
  const f=$('.field');if(!f)return;const c=k=>{const e=at('person:'+k);return[e.offsetLeft+e.offsetWidth/2,e.offsetTop+e.offsetHeight/2]},g=k=>S.ppl==='all'||person(k)[2]===S.ppl;
  const l=EDGES.map(([a,b,was])=>{const p=c(a),q=c(b),mine=a===S.person||b===S.person,on=g(a)||g(b);return[mine?1:0,`<path d="M${p}L${q}" stroke="${mine?'#9c9c9c':on?'#333':'#1c1c1c'}" stroke-width="${mine?1.600:1.300}"${was?' stroke-dasharray="5 5"':''}/>`]});
  $('.wires',f).innerHTML=l.sort((a,b)=>a[0]-b[0]).map(x=>x[1]).join('')}
/* calendar: the part of today that is already used up ends in battlements */
function dusk(){
  $$('.ev:not(.due1)').forEach(e=>{const c=getComputedStyle(e),n=Math.max(1,Math.floor((e.clientHeight-2*parseFloat(c.paddingTop)+3)/18));e.classList.remove('tight');e.style.setProperty('--l',n);if($('.h',e).offsetHeight+17>e.clientHeight-2*parseFloat(c.paddingTop)+3)e.classList.add('tight')});const g=$('.gone');if(!g)return;const d=g.parentElement,s=$('.slot',d),h=s.offsetTop+s.clientHeight*(NOW-8)/12,w=d.clientWidth,n=Math.max(7,Math.round(w/13)|1),q=w/n;let p=`0 0,${w}px 0`;
  for(let i=n-1;i>=0;i--){const y=(h+(i%2?0:5)+(S.amt?(g.jig||[])[i]||0:0)).toFixed(1);p+=`,${((i+1)*q).toFixed(1)}px ${y}px,${(i*q).toFixed(1)}px ${y}px`}
  g.style.height=h+14+'px';g.style.clipPath=`polygon(${p})`}
/* canvas: lines run like joints, straight and square */
function joints(){
  const m=$('.map');if(!m)return;const b=k=>{const c=by(CARDS,k);return[c.x,c.y,c.w,c.h]},P=([x,y,w,h],s)=>s==='r'?[x+w,y+h/2]:s==='l'?[x,y+h/2]:s==='t'?[x+w/2,y]:[x+w/2,y+h];
  let o='';for(const[a,s,c,e,t]of LINKS){
    const p=P(b(a),s),q=P(b(c),e),hot=S.card===a||S.card===c,H=s==='r'||s==='l',mx=(p[0]+q[0])/2,my=(p[1]+q[1])/2,sx=Math.sign(q[0]-p[0])||1,sy=Math.sign(q[1]-p[1])||1,r=Math.min(7,Math.abs(q[0]-p[0])/2,Math.abs(q[1]-p[1])/2);
    const d=r<1?`M${p}L${q}`:H?`M${p}H${mx-r*sx}Q${mx} ${p[1]} ${mx} ${p[1]+r*sy}V${q[1]-r*sy}Q${mx} ${q[1]} ${mx+r*sx} ${q[1]}H${q[0]}`:`M${p}V${my-r*sy}Q${p[0]} ${my} ${p[0]+r*sx} ${my}H${q[0]-r*sx}Q${q[0]} ${my} ${q[0]} ${my+r*sy}V${q[1]}`;
    const tw=t.length*6.400+12,inn=SLABS.some(z=>mx>z[0]&&mx<z[0]+z[2]&&my>z[1]&&my<z[1]+z[3]);o+=`<g class="${hot?'hot':''}"><path d="${d}"/><rect x="${mx-tw/2}" y="${my-9}" width="${tw}" height="18" fill="${inn?'#0c0c0c':'#000'}"/><text x="${mx}" y="${my+4}">${t}</text></g>`}
  $('.wires',m).innerHTML=o}
function board(){const b=$('.board'),m=$('.map'),f=Math.min(1.250,(b.clientWidth-36)/1140,(b.clientHeight-30)/650),k=f>1&&f<1.1?1:f;m.style.setProperty('--k',k.toFixed(3));b.k=k;m.style.left=Math.round((b.clientWidth-1140*k)/2)+'px';m.style.top=Math.round((b.clientHeight-650*k)/2)+'px';$('.zm').textContent=Math.round(k*100)+'%';joints();Guest.start()}

/* ------------------------------------------------------------------- frame */
const TABS=['library','people','tasks','calendar','canvas','agents'];
function chrome(){
  const run=THREADS.some(t=>t.s==='run');
  $('#top').innerHTML=`<button class="proj st t" data-k="project" data-go="home"><span class="lights"><i></i><i></i><i></i></span><span>${PROJECT}</span></button>${TABS.map(t=>`<button class="tab st t${S.sec===t?' on':''}" data-k="tab:${t}" data-go="tab:${t}"><span>${t[0].toUpperCase()+t.slice(1)}</span>${t==='agents'&&run?act(!S.off):''}</button>`).join('')}<button class="find st t" data-k="find" data-act="find">${ic('find')}<span>Search or run a command</span><span class="sp"></span><span class="key">${CMD}K</span></button><button class="sync st t" data-k="sync" data-act="sync" aria-label="${S.off?'Offline':'Synced'}">${act(S.off)}<span>${S.off?'Offline':'Synced'}</span></button>`}
function render(){
  const v=V[S.sec]();$('#body').innerHTML=v.side+v.main+(v.insp||'');if(!$('.keep'))K.mount(null);v.mount&&v.mount();
  $$('#top .tab').forEach(b=>b.classList.toggle('on',b.dataset.go==='tab:'+S.sec));B.relink();L.scan();return v}
