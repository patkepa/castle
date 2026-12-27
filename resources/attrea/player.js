// Merwath's drawing interface with persistent SVG groups and pupil masks.
function createPortrait(stage,prefix='') {
    const num = n => Math.round(n*1000)/1000;
    const move = (x,y) => `translate(${num(x)} ${num(y)}) `;
    const model = attrea({
        num, move,
        path: (d,fill) => `<path fill="${fill}" d="${d}"/>`,
        turn: (a,x,y) => `rotate(${num(a)} ${x} ${y}) `,
        scale: (a,b,x,y) => move(x,y) + `scale(${num(a)} ${num(b)}) ` + move(-x,-y)
    });
    const paints = stage.querySelector('#'+prefix+'paints');
    const drawing = stage.querySelector('#'+prefix+'drawing');
    const layers = new Map();
    const svg = name => document.createElementNS(stage.namespaceURI, name);

    function add(name, transform, art, mask) {
        if (!layers.has(name)) {
            const node = svg('g');
            node.id = prefix+name;
            drawing.append(node);
            if (mask) {
                const clip = svg('clipPath');
                clip.id = prefix+name+'-mask';
                clip.append(svg('path'));
                paints.append(clip);
                node.setAttribute('clip-path', `url(#${clip.id})`);
            }
            layers.set(name,{node,clip:mask && paints.querySelector('#'+prefix+name+'-mask path')});
        }
        const layer = layers.get(name);
        layer.node.setAttribute('transform',transform);
        if (layer.art !== art) {
            layer.art = art;
            layer.node.innerHTML = art;
        }
        if (mask) layer.clip.setAttribute('d',mask);
    }

    const echoes = stage.querySelector('#'+prefix+'echoes');
    const strips = [-1,1].map((dir,i)=>{
        const id = prefix+'displace'+i;
        paints.insertAdjacentHTML('beforeend',`<clipPath id="${id}"><path/></clipPath>`);
        const group = svg('g');
        group.setAttribute('clip-path',`url(#${id})`);
        group.innerHTML = `<use href="#${prefix}${i?'Right':'Left'}-trail"/><use href="#${prefix}Crown"/><use href="#${prefix}Cape"/>`;
        echoes.append(group);
        return {dir,group,mask:paints.querySelector('#'+id+' path')};
    });
    const sparks = svg('path');
    sparks.setAttribute('fill','#faf8ff');
    echoes.append(sparks);

    // Silhouette fragments cross the *outside* locks. Envelopes overlap at
    // low intensity, without strobing or moving the face out of registration.
    function glitch(time, amount) {
        echoes.style.display = amount ? '' : 'none';
        if (!amount) return;
        let shards = '';
        for (const {dir,group,mask} of strips) {
            const beat = (Math.sin(time*Math.PI/3+dir)+1)/2;
            let cuts = '';
            const dx = dir*amount*(49+beat*76);
            for (let i=0;i<5+amount*11;i++) {
                const phase = time*.5+i*2.7+dir*.6;
                const wave = Math.sin(phase*Math.PI/3);
                const y = 257+(i*137+(dir+1)*82)%744+20*wave;
                const edge = Math.min(537,313+.46*y,899-.47*y);
                const x = 628+dir*(edge-99-amount*60+32*wave);
                const length = dir*(149+96*amount);
                const height = 1+amount*(5+3*(i%4))*(1+wave);
                cuts += `M${x} ${y}h${length}v${height}h${-length}Z`;
                const w = dir*(10+Math.abs(wave)*136*amount);
                shards += `M${628+dir*(edge+17)+dx} ${y+4}h${w}v${.75+amount*1.6}h${-w}Z`;
                if (i%2) shards += `M${x+length} ${y-7}h${4+6*amount}v${3+5*amount}h${-4-6*amount}Z`;
            }
            mask.setAttribute('d',cuts);
            group.setAttribute('transform',move(dx,0));
            group.setAttribute('opacity',Math.min(1,amount*(2.03+beat)));
        }
        sparks.setAttribute('d',shards);
        sparks.setAttribute('opacity',Math.min(.86,amount*2.15));
    }

    // The local SDK build swaps in the compiled model after a successful
    // first draw. The SVG stays available for the displaced edge fragments.
    let renderer, lastPose, canvas, resize;
    function fallback() {
        delete stage.dataset.renderer;
        resize?.disconnect();
        canvas?.remove();
        const active = renderer;
        renderer = undefined;
        active?.release();
    }
    function drawLive(pose,dt) {
        try {
            const values={...CubismPose.parameters(pose,'performance'),...Peek.parameters(pose),...Hands.parameters(pose)};
            if (renderer.drawParameters(values,dt,false)) stage.dataset.renderer='live2d';
        } catch (error) {
            fallback();
            console.warn('Using the vector portrait',error);
        }
    }
    if (!prefix && window.openCubism && window.AttreaData && !new URLSearchParams(location.search).has('svg')) {
        canvas=document.createElement('canvas');
        canvas.id='cubism';
        canvas.setAttribute('aria-hidden','true');
        stage.before(canvas);
        window.openCubism(fallback,window.AttreaData).then(surface=>{
            if (!canvas.isConnected) return surface.release();
            renderer=surface;
            resize=new ResizeObserver(()=>{ if (renderer && lastPose) drawLive(lastPose,0); });
            resize.observe(canvas);
            if (lastPose) drawLive(lastPose,0);
        }).catch(error=>{
            fallback();
            console.warn('Using the vector portrait',error);
        });
    }

    return (pose,dt,amount) => {
        lastPose=pose;
        const placement=Peek.transform(pose);
        drawing.setAttribute('transform',placement);
        echoes.setAttribute('transform',placement);
        model.draw(add,{hand:0,...pose});
        if (renderer) drawLive(pose,dt);
        glitch(pose.clock,amount);
    };
}
