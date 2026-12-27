// The interactive preview and the transparent single-take player.
function createTheater(paint,params,isPaused) {
    const $=selector=>document.querySelector(selector);
    const {takes,byId,sample}=Encounters;
    const touch=$('#touch'), front=$('#in-front'), back=$('#behind'), glass=$('#glass');
    const twin=$('#copy'), playlist=$('#playlist');
    const twinPaint=createPortrait(twin,'copy-');
    const tour=$('#tour');
    const icons={
        breach:['Breach','M1 14h4l4-4h3V8h9v3h3l4 4h3M3 17h4l3 4h5v2h7v-3h4l2-2M14 15a2.8 2.8 0 1 1 5.6 0 2.8 2.8 0 1 1-5.6 0ZM7 6h4m12 18h4'],
        caught:['Caught','M2 16q14-17 28 0-14 17-28 0Zm9 0a5 5 0 1 0 10 0 5 5 0 1 0-10 0ZM16 5V2M6 8 4 5m22 3 2-3'],
        knock:['Knock','M10 16a6 6 0 1 0 12 0 6 6 0 1 0-12 0Zm-5 0a11 11 0 1 0 22 0 11 11 0 1 0-22 0Zm9 0h4m-2-2v4'],
        thief:['Cursor','M6 4l21 13-9 1 5 9-5 2-5-10-6 7Zm15 3 3-4m0 8 6-1M16 5l-1-3'],
        gravity:['Gravity','M4 4h24M16 9v20m-6-6 6 6 6-6M7 9v6m18-6v10'],
        sleep:['Sleep','M25 21A12 12 0 0 1 12 4 12 12 0 1 0 25 21ZM22 3l1 5 5 1-5 1-1 5-1-5-5-1 5-1Z'],
        duplicate:['Duplicate','M3 16a9 9 0 1 0 18 0 9 9 0 1 0-18 0Zm8 0a9 9 0 1 0 18 0 9 9 0 1 0-18 0Z'],
        key:['Key','M17 11a5 5 0 1 1 6 5 5 5 0 1 1-9 3L4 29l-2-3 3-3-2-2 2-2 2 2 5-5a5 5 0 1 1 5-5Zm0 2 2 2']
    };
    // Only the opt-in quiet preview remembers successful interactions.
    // Keep no coordinates, messages, dates or note content.
    const ambient=params.has('ambient');
    const memory='castle.attrea.familiarity';
    let replies=0,waiting=false,quiet=0,visit=0;
    if (ambient) {
        try {
            const saved=Number(localStorage.getItem(memory));
            if (Number.isInteger(saved) && saved>=0 && saved<=6) replies=saved;
        } catch { /* Offline players can run without storage. */ }
    }
    function familiar() {
        if (!ambient || input.remembered || replies>=6) return;
        input.remembered=true;
        replies++;
        try { localStorage.setItem(memory,String(replies)); } catch {}
    }
    const requested=byId(params.get('act'));
    let take=requested || (ambient?byId('caught'):takes[0]);
    let cycle=!requested && !ambient;
    let t=0,input={};
    const active=()=>document.body.dataset.scene==='encounters';
    function setCycle(on) {
        cycle=on;
        tour.setAttribute('aria-pressed',String(on));
    }
    function hint() {
        if (isPaused()) return 'Press play to watch her move.';
        switch(take.id) {
        case 'breach': return '“I found a way through.”';
        case 'caught': return t<3?'Move closer or tap to catch her.':t<5.4?'“You didn’t see me.”':'“Still there?”';
        case 'knock': return input.answered?'“Oh. You heard me.”':t<1.86?'Wait for two knocks.':t<5.5?'Tap the glass to knock back.':'“Anybody home?”';
        case 'thief': return t<1.55?'Move your cursor across the glass.':t<4.56?'“Does this belong to you?”':'“Catch.”';
        case 'gravity': return t<2.6?'“I’ve got this.”':t<4.44?'…':'“That was intentional.”';
        case 'sleep': return t<7?'Tap to wake her.':'“I was keeping your place.”';
        case 'duplicate': return t<2?'“There’s someone else here.”':'“Which one of us did you call?”';
        case 'key': return t<4.9?'“One key doesn’t belong to Castle.”':'“You’re not supposed to know about this one.”';
        }
    }
    function rest() {
        clean();
        waiting=true;
        quiet=0;
        touch.parentNode.hidden=true;
        const level=replies>=6?'Keeper':replies>=3?'Companion':replies?'Acquaintance':'Stranger';
        $('#act-name').textContent=level;
        $('#hint').textContent='Attrea will return when the window is quiet.';
        for (const button of playlist.children) button.setAttribute('aria-pressed','false');
    }
    function draw(dt=0) {
        if (waiting) {
            quiet+=dt;
            if (quiet>=90) {
                const order=['sleep','caught','knock'];
                if (replies>=1) order.push('thief','gravity');
                if (replies>=3) order.push('duplicate','breach');
                if (replies>=6) order.push('key');
                start(byId(order[visit++%order.length]));
            }
            return;
        }
        t+=dt;
        if (t>=take.duration) {
            if (ambient && !cycle) rest();
            else start(cycle?relative(1):take);
            return;
        }
        const {id}=take;
        if (id==='breach') {
            const w=1-Math.exp(-dt*9);
            input.aimX+=(input.x-input.aimX)*w;
            input.aimY+=(input.y-input.aimY)*w;
        }
        if (id==='caught' && input.near && t>=1.18 && t<3) t=3;
        if (id==='knock' && input.reply && t>=2.92 && !input.answered) {
            input.tapAt+=5.5-t;
            t=5.5;
            input.answered=true;
        }
        const p=sample(id,t,input);
        const prompt=hint();
        if ($('#hint').textContent!==prompt) $('#hint').textContent=prompt;
        // Once her shoulders clear the ledge, carry the entire canvas
        // down. The standalone motion still travels through its own bounds.
        const pose=id==='gravity'?{...p,peekY:Math.min(p.peekY,-.155)}:p;
        paint(pose,dt,id==='breach'?.76:.27);
        Effects.draw(id,p,input,touch,back,front);
        if (id==='duplicate') {
            const other=sample(id,t,input,true);
            twinPaint(other,dt,.36+other.dissolve*.62);
            $('#copy-hands').innerHTML=Effects.twin(other,t,twin);
        }
    }
    function clean() {
        waiting=false;
        touch.parentNode.hidden=false;
        delete document.body.dataset.act;
        touch.removeAttribute('style');
        touch.parentNode.style.removeProperty('--zoom');
        touch.disabled=false;
        front.replaceChildren();
        back.replaceChildren();
    }
    function start(next=take) {
        clean();
        touch.disabled=true;
        take=next;
        input={aimX:0,aimY:0,x:0,y:0};
        t=isPaused()?take.hold:0;
        document.body.dataset.act=take.id;
        $('#act-name').textContent=take.title;
        for (const button of playlist.children) {
            button.setAttribute('aria-pressed',String(button.dataset.act===take.id));
        }
        draw();
    }
    function relative(step) {
        return takes[(takes.indexOf(take)+step+takes.length)%takes.length];
    }
    function choose(next) {
        setCycle(false);
        start(next);
    }
    function key(e) {
        if (e.key==='ArrowRight'||e.key==='ArrowLeft') {
            e.preventDefault();
            choose(relative(e.key==='ArrowRight'?1:-1));
        }
        if (e.code==='KeyR') start();
        if (/^[1-8]$/.test(e.key)) choose(takes[e.key-1]);
    }
    for (const [i,item] of takes.entries()) {
        const button=document.createElement('button');
        const [label,d]=icons[item.id];
        button.type='button';
        button.dataset.act=item.id;
        button.setAttribute('aria-label',item.title);
        button.title=`${item.title} (${i+1})`;
        button.innerHTML=`<svg viewBox="0 0 32 32" aria-hidden="true"><path d="${d}"/></svg><span>${label}</span>`;
        button.onclick=()=>choose(item);
        playlist.append(button);
    }
    setCycle(cycle);
    tour.onclick=()=>{
        setCycle(!cycle);
        if (waiting) start();
    };
    $('#restart').onclick=()=>start();

    function local(event) {
        const {x,y}=new DOMPoint(event.clientX,event.clientY).matrixTransform(front.getScreenCTM().inverse());
        return [x,y];
    }
    function react(event,tapped) {
        if (!active() || isPaused() || waiting) return;
        const [x,y]=tapped && !event.detail?[627,627]:local(event);
        switch(take.id) {
        case 'caught':
            if (t<3 && (tapped || (x>741 && y>159 && y<1038))) {
                input.near=true;
                familiar();
            }
            break;
        case 'knock':
            if (tapped && t>=1.14 && t<5.5) {
                input.tapAt=t;
                input.reply=[x,y];
                familiar();
            }
            break;
        case 'thief':
            if (t<.62) input.from=[x,y];
            if (t<4.56) input.to=[x,y];
            break;
        case 'sleep':
            if (tapped && t>=2 && t<7) {
                t=7;
                familiar();
            }
            break;
        case 'breach':
            input.x=Math.tanh((x-627)/320);
            input.y=Math.tanh((y-680)/148);
            break;
        }
    }
    if (ambient) {
        for (const type of ['pointermove','pointerdown','keydown','wheel']) {
            window.addEventListener(type,()=>{quiet=0;},{passive:true});
        }
    }
    glass.addEventListener('pointermove',e=>react(e,false),{passive:true});
    glass.addEventListener('click',e=>react(e,true));
    return {start:()=>start(),draw,clean,key};
}
