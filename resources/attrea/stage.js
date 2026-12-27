(() => {
    const $ = selector => document.querySelector(selector);
    const params = new URLSearchParams(location.search);
    const scenes = [...document.querySelectorAll('nav button')];
    const expressions = [
        ['idle','Idle','I heard you turn the page.'],
        ['smirk','Smile','You left the light on for me.'],
        ['sad','Pensive','Some pages remember the rain.'],
        ['mad','Stern','Leave that door locked.'],
        ['talk','Talk','The west tower is awake again.']
    ];
    const reduce = matchMedia('(prefers-reduced-motion: reduce)');
    let paused = reduce.matches;
    let scene, mode, play, time = 0, last = 0, current, tick;
    let peekStart=0, peekSide=1, spoken=-10, duration=0;
    const directions=[...document.querySelectorAll('.edges button')];
    const fingers=[...document.querySelectorAll('.sill img')];
    const requested=params.get('edge');
    let retreat=null;
    let cycle=!Peek.edges.includes(requested);
    let edge=cycle ? 'sill' : requested;
    let level = Number($('#level').value)/100;
    const paint = createPortrait($('#stage'));
    const theater = createTheater(paint,params,()=>paused);

    function sky() {
        let detail = '';
        for (let i=0;i<144;i++) {
            const size = i%4===0 ? 13 : i%2===0 ? 7 : 3;
            detail += `<path transform="rotate(${i*2.5})" d="M0 -${351-size}V-${351+size*.45}" opacity="${i%4===0?.8:.46}"/>`;
        }
        for (const [deg,r] of [[-58,293],[-54,291],[-48,294],[-32,364],[-12,365],[35,364],[54,284],[72,281],[76,365],[96,354]]) {
            detail += `<circle transform="rotate(${deg})" cx="0" cy="-${r}" r="${r<300?2.3:1.15}"/>`;
        }
        $('#astrolabe').innerHTML = `<g stroke="currentColor" fill="none" stroke-width=".95">
            <circle r="362" opacity=".38"/><circle r="348" opacity=".78"/>
            <circle r="356" opacity=".48" stroke-dasharray="1 9"/>
            <circle r="293" opacity=".42"/><circle r="286" opacity=".4" stroke-dasharray="3 7"/>
            <circle r="271" opacity=".38" stroke-dasharray="224 74 40 170"/>
            <path d="M-187 -317L-125 -212M-298 -215L-204 -146M-364 0H366M0 -377V-288"
                 stroke-dasharray="2 3" opacity=".5"/>
            ${detail}
        </g>` + [-90,0,90].map(angle=>`<g transform="rotate(${angle}) translate(0 -348)">
            <path d="M0-34L2 0L0 34L-2 0M-23 0L0-2L23 0L0 2" fill="currentColor"/>
            <path d="M-10-10L10 10M10-10L-10 10" stroke="white" opacity=".7"/>
        </g>`).join('');
        for (let i=0;i<36;i++) {
            const star = document.createElement('i');
            const size = i%3===0 ? 2 : 1;
            star.style.cssText = `width:${size}px;height:${size}px;left:${(i*37.2)%99}%;top:${10+(i*19.7)%78}%;opacity:${.3+(i%6)*.1}`;
            $('.sky').append(star);
        }
    }

    function setCycle(on) {
        cycle=on;
        $('#cycle').setAttribute('aria-pressed',String(cycle));
    }
    function highlight(next) {
        for (const button of directions) {
            button.setAttribute('aria-pressed',String(button.dataset.edge===next));
        }
    }
    function startPeek(next) {
        retreat=null;
        edge=next;
        document.body.dataset.edge=edge;
        document.body.style.setProperty('--sill-side',peekSide);
        highlight(edge);
        // Reduced motion and paused switches hold a readable, fully exposed pose.
        peekStart=time-(paused ? Peek.hold : 0);
        play=Motion.playback('showreel',()=>Peek.cues(edge,time-peekStart));
    }
    function chooseEdge(next,replay=false) {
        if (!replay) setCycle(false);
        const t=time-peekStart;
        if (paused || t<.24 || t>=7.22) {
            startPeek(next);
        } else {
            // Finish withdrawing from the old edge before moving the window.
            // Rapid choices replace the destination without restarting the exit.
            if (!retreat) retreat={at:time,from:current};
            retreat.next=next;
            highlight(next);
        }
        draw();
    }

    // One clock drives the portrait, window reveal and glints. Pausing also
    // freezes the spring samples so resuming can't introduce a time jump.
    function draw(dt=0) {
        time += dt;
        if (scene==='encounters') return theater.draw(dt);
        if (retreat && time-retreat.at>=.31) startPeek(retreat.next);
        if (scene==='peek' && !retreat && time-peekStart>=Peek.duration) {
            if (edge==='sill') peekSide*=-1;
            const next=Peek.edges[(Peek.edges.indexOf(edge)+1)%Peek.edges.length];
            startPeek(cycle ? next : edge);
        }
        play.advance(dt * (scene==='peek' || mode==='talk' || mode==='showreel' ? 1 : .72));
        const pose = play.frame();
        const age = time-spoken;
        if (scene==='peek') {
            const exit=retreat ? Motion.ease(time-retreat.at,0,.31) : 0;
            if (retreat) {
                const end=Peek.cues(edge,Peek.duration);
                for(const key of ['peekX','peekY','angle']) {
                    pose[key]=retreat.from[key]*(1-exit)+end[key]*exit;
                }
            }
            fingers.forEach((finger,i)=>{
                const grip=Peek.grip(edge,(retreat?.at ?? time)-peekStart,i)*(1-exit);
                finger.style.setProperty('--grip',grip);
            });
        }
        if (scene==='chat') {
            pose.yaw = .55+.42*pose.yaw;
            pose.gazeX = .55+.42*pose.gazeX;
            pose.roll += 2.4;
            if (age<duration && !paused) {
                const voice = Motion.pose('talk',age%1.85);
                pose.open = voice.open;
                pose.round = voice.round;
                pose.brow += .35*voice.open;
                pose.pitch += .13*Math.sin(age*5);
            }
        }
        if (scene==='portrait' || scene==='transparent') {
            if (mode==='sad') pose.blink = Math.max(pose.blink,pose.sad);
            if (paused && mode==='talk' && !current) pose.open=.85;
        }
        current=pose;
        paint(pose,dt,level);
        $('#astrolabe').style.transform = `rotate(${Math.sin(time*Math.PI/6)*1.6}deg)`;
    }

    function animate(now) {
        const dt = last ? Math.min((now-last)/1000,.065) : 0;
        if (!last || dt>=1/60-.001) {
            draw(dt);
            last=now;
        }
        tick=requestAnimationFrame(animate);
    }
    function run() {
        cancelAnimationFrame(tick);
        last=0;
        if (!paused && !document.hidden) tick=requestAnimationFrame(animate);
    }
    function icon(button,id,label,key) {
        button.setAttribute('aria-label',label);
        button.title = `${label} (${key})`;
        button.querySelector('use').setAttribute('href','#'+id);
    }
    function pause(value) {
        paused=value;
        document.body.classList.toggle('paused',paused);
        if (scene==='encounters') theater.draw();
        icon($('#toggle'),paused?'play':'pause',paused?'Play':'Pause','Space');
        run();
    }
    function select(next) {
        const item = expressions.find(([id])=>id===next);
        mode = item || next==='showreel' ? next : 'idle';
        if (paused || !play) {
            play=Motion.playback(mode);
            current=null;
        } else play.choose(mode);
        for (const button of $('.expressions').children) {
            button.setAttribute('aria-pressed',button.dataset.mode===mode);
        }
        $('#quote').textContent = '“'+(item||expressions[0])[2]+'”';
        draw();
    }
    function switchScene(next) {
        if (scene==='encounters') theater.clean();
        scene=next;
        document.body.dataset.scene=scene;
        for (const button of scenes) {
            const active=button.dataset.view===scene;
            button.setAttribute('aria-pressed',active);
            $('#'+button.dataset.view).hidden=!active;
        }
        play=null;
        retreat=null;
        if (scene==='peek') {
            startPeek(edge);
            draw();
            return;
        }
        delete document.body.dataset.edge;
        if (scene==='encounters') return theater.start();
        if (scene==='chat') {
            spoken=time; duration=1.75;
            $('#thread').scrollTop=$('#thread').scrollHeight;
        }
        select(scene==='portrait' || scene==='transparent' ? params.get('mode') || 'idle' : 'idle');
    }
    for (const [mode,label] of expressions) {
        const button = document.createElement('button');
        button.type='button';
        button.dataset.mode=mode;
        const thumbnail=label.toLowerCase();
        const source=window.AttreaThumbs?.[thumbnail] || `art/${thumbnail}.png`;
        button.innerHTML=`<span>${label}</span><img src="${source}" alt="">`;
        button.addEventListener('click',()=>select(mode));
        $('.expressions').append(button);
    }
    for (const button of scenes) button.addEventListener('click',()=>switchScene(button.dataset.view));

    $('#level').addEventListener('input',event=>{
        level=Number(event.target.value)/100;
        const text=event.target.value+'%';
        event.target.style.setProperty('--value',text);
        event.target.setAttribute('aria-valuetext',text);
        $('output').textContent=text;
        paint(current,0,level);
    });
    $('#toggle').onclick=()=>pause(!paused);
    setCycle(cycle);
    for(const button of directions) button.onclick=()=>chooseEdge(button.dataset.edge);
    $('#cycle').onclick=()=>setCycle(!cycle);
    $('#again').onclick=()=>{
        if (edge==='sill') peekSide*=-1;
        chooseEdge(retreat?.next || edge,true);
    };
    $('#touch').onclick=()=>{
        if (paused) {
            paint({...current,wink:1,blink:0,smile:1},0,level);
        } else play.tap();
    };
    window.addEventListener('pointermove',event=>{
        if (scene==='encounters' || paused || event.pointerType==='touch') return;
        const {left,top,width,height}=$('#stage').getBoundingClientRect();
        // Invert the root transform before aiming. Screen down is local up
        // while she hangs from the ceiling.
        const {angle=0,peekX=0,peekY=0}=current;
        const a=angle*Math.PI/180, cos=Math.cos(a), sin=Math.sin(a);
        const dx=(event.clientX-left)/width-.5-peekX;
        const dy=(event.clientY-top)/height-.5-peekY;
        const x=(dx*cos+dy*sin)/.4;
        const y=(dy*cos-dx*sin-.05)/.49;
        play.aim(Math.tanh(x),Math.tanh(y));
    },{passive:true});
    document.documentElement.addEventListener('pointerleave',()=>play?.leave());
    document.addEventListener('visibilitychange',run);
    reduce.addEventListener('change',()=>pause(reduce.matches));
    const screenButton=$('#screen');
    const full = () => document.fullscreenElement || document.webkitFullscreenElement;
    const updateScreen=()=>icon(screenButton,full()?'collapse':'expand',full()?'Exit full screen':'Full screen','F');
    const root=document.documentElement;
    const expand = root.requestFullscreen || root.webkitRequestFullscreen;
    screenButton.hidden=!expand || document.fullscreenEnabled===false;
    screenButton.onclick=async()=>{
        try {
            if (full()) await (document.exitFullscreen||document.webkitExitFullscreen).call(document);
            else await expand.call(root);
        } catch { screenButton.hidden=true; }
    };
    document.addEventListener('fullscreenchange',updateScreen);
    document.addEventListener('webkitfullscreenchange',updateScreen);
    window.addEventListener('keydown',e=>{
        if (e.target.closest('input') || e.metaKey || e.ctrlKey || e.altKey || e.repeat) return;
        if (e.code==='Space' && !e.target.closest('button')) {e.preventDefault();pause(!paused);}
        if (e.code==='KeyF') screenButton.click();
        if (scene==='encounters') {
            if (e.key==='Escape') switchScene('portrait');
            else theater.key(e);
        }
        if (scene==='peek') {
            const direction=directions.find(b=>b.getAttribute('aria-keyshortcuts')===e.key);
            if (direction) {
                e.preventDefault();
                chooseEdge(direction.dataset.edge);
            }
        }
        if (scene==='portrait' && /^[1-6]$/.test(e.key)) select(expressions[e.key-1]?.[0]||'showreel');
    });
    sky();
    const view=params.get('scene');
    const overlay=params.has('transparent');
    if (view==='peek' && overlay) document.body.classList.add('peek-overlay');
    if (view==='encounters' && overlay) document.body.classList.add('encounter-overlay');
    switchScene(['peek','encounters'].includes(view) ? view : overlay ? 'transparent' : view==='chat' ? 'chat' : 'portrait');
    pause(paused);

    // A private character audition. No library reads, network calls or saved messages.
    const dialogue = [
        [/who are you|name|attrea|about you/i,'Attrea. I keep the keys to Castle. All but one.'],
        [/key|unlock|door/i,'It opens the room where unfinished thoughts go. I leave it unlocked for you.'],
        [/window|peek|hiding|see you/i,'I thought you’d only notice the tips of my fingers.'],
        [/glitch|pixel|flicker|disappear/i,'Sometimes two pages turn at once. For a moment, I’m on both.'],
        [/book|read|page|note|writ/i,'Leave a little room in the margin. I like to sit there while you write.'],
        [/tower|light|castle/i,'The west tower has one more window at night. Count them with me.'],
        [/\b(hi|hello|hey|greetings)\b/i,'Hello. Come closer. The walls here have very good hearing.'],
        [/thank|bye|goodnight/i,'I’ll keep your place until you come back.'],
        [/how are you|feeling/i,'A little scattered at the edges. Better now that you’re here.'],
        [/help|what can you do/i,'Ask me about the key, the west tower, or why I flicker.']
    ];
    const asides = [
        'I’d like to put a bookmark there. What happens next?',
        'The ink is still wet. Give it a moment.',
        'There’s an echo of that in the west tower. I heard it just before you arrived.'
    ];
    let aside=0;
    const field=$('form input'), thread=$('#thread'), send=$('form button');
    function append(text,fromUser) {
        const line=document.createElement('p');
        line.className=fromUser?'sent':'reply';
        line.textContent=fromUser ? text : '“'+text+'”';
        thread.append(line);
        thread.classList.toggle('overflowing',thread.scrollHeight > thread.clientHeight);
        thread.scrollTop=thread.scrollHeight;
    }
    function answer(raw) {
        const text=raw.trim();
        if (!text) return;
        $('#suggestions').hidden=true;
        append(text,true);
        const reply=dialogue.find(([pattern])=>pattern.test(text))?.[1]||asides[aside++%asides.length];
        append(reply,false);
        field.value='';
        send.disabled=true;
        spoken=time;
        duration=Math.min(5,reply.length/18);
        play.choose('idle');
        if (paused) paint({...current,smile:.56},0,level);
    }
    $('#suggestions').addEventListener('click',e=>{
        if (e.target.tagName==='BUTTON') answer(e.target.textContent);
    });
    field.oninput=()=>{send.disabled=!field.value.trim();};
    $('form').onsubmit=e=>{e.preventDefault();answer(field.value);field.focus();};
})();
