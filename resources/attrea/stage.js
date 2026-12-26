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
    let peekStart = 0, peekSide = 1, spoken = -10, duration = 0;
    let level = Number($('#level').value)/100;
    const paint = createPortrait($('#stage'));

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

    // One clock drives the portrait, window reveal and glints. Pausing also
    // freezes the spring samples so resuming can't introduce a time jump.
    function draw(dt=0) {
        time += dt;
        play.advance(dt * (mode==='talk' || mode==='showreel' ? 1 : .72));
        const pose = play.frame();
        const age = time-spoken;
        const windowPeek = scene==='peek';
        if (windowPeek) {
            const t = time-peekStart;
            const reveal = paused && !dt && t===0 ? 1 : Motion.ease(t,.28,1.2) - Motion.ease(t,6.6,7.23);
            document.body.style.setProperty('--rise',reveal);
            document.body.style.setProperty('--peek-x',`calc(var(--note-width) * ${peekSide} * var(--position))`);
            $('.sill').style.opacity = Motion.ease(reveal,.04,.32);
            pose.pitch += .26;
            pose.roll -= 3*peekSide;
            pose.gazeY += .28;
            if (t >= 9.2) { peekStart=time; peekSide*=-1; }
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
        scene=next;
        document.body.dataset.scene=scene;
        for (const button of scenes) {
            const active=button.dataset.view===scene;
            button.setAttribute('aria-pressed',active);
            $('#'+button.dataset.view).hidden=!active;
        }
        if (scene==='peek') {peekStart=time;peekSide=1;}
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
    $('#again').onclick=()=>{
        peekStart=time;
        peekSide*=-1;
        play.tap();
        draw();
    };
    $('#touch').onclick=()=>{
        if (paused) {
            paint({...current,wink:1,blink:0,smile:1},0,level);
        } else play.tap();
    };
    window.addEventListener('pointermove',event=>{
        if (paused || event.pointerType==='touch') return;
        const {left,top,width,height}=$('#stage').getBoundingClientRect();
        const x=(event.clientX-left-width*.5)/(width*.4);
        const y=(event.clientY-top-height*.54)/(height*.49);
        play.aim(Math.tanh(x),Math.tanh(y));
    },{passive:true});
    document.documentElement.addEventListener('pointerleave',()=>play.leave());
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
        if (scene==='portrait' && /^[1-6]$/.test(e.key)) select(expressions[e.key-1]?.[0]||'showreel');
    });
    sky();
    switchScene(params.has('transparent') ? 'transparent' : ['chat','peek'].includes(params.get('scene')) ? params.get('scene') : 'portrait');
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
