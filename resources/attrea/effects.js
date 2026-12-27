// Scenery that must cross the edge of the model's canvas. All coordinates
// refer to the square drawing, so the fingers stay on the seam at any size.
const Effects=(()=>{
    const {ease,clamp}=Motion;
    const {mix}=Encounters;
    const group=(x,y,k,art,angle=0)=>`<g transform="translate(${x} ${y}) rotate(${angle}) scale(${k})">${art}</g>`;
    const opacity=(amount,art)=>amount<=0?'':`<g opacity="${amount}">${art}</g>`;
    const star=(x,y,k=1)=>group(x,y,k,'<use href="#star" x="-16" y="-20" width="32" height="40" color="white"/>');
    const line=(d,w=2)=>`<path d="${d}" fill="none" stroke="#fff" stroke-width="${w}" stroke-linecap="round"/>`;
    const circle=(x,y,r,w=2)=>`<circle cx="${x}" cy="${y}" r="${r}" fill="none" stroke="white" stroke-width="${w}"/>`;
    const dots=(n,f)=>Array.from({length:n},(_,i)=>f(i)).join('');
    function fingers(x,y,k,angle,amount,flip=1) {
        if (amount<=0) return '';
        return group(x,y,k,`<use href="#grip" x="-87" y="-47" width="174" height="106"
            transform="scale(${flip} ${amount})"/>`,angle);
    }
    function rings(x,y,age) {
        if (age<0 || age>.86) return '';
        return dots(3,i=>{
            const u=clamp((age-i*.078)/.62);
            return opacity((1-u)**1.4,circle(x,y,25+259*(1-(1-u)**2),i?4:8));
        })+dots(8,i=>group(x,y,1,opacity(1-age*3,line(`M0 ${-74-age*295}v-37`,7)),45*i+12));
    }
    function flash(x,y,t,k) {
        return group(x,y,k*(1+.07*Math.sin(6*t)),star(0,0,2.4)+star(56,-67,.9)+star(-49,31,.6));
    }

    function breach(p,t,touch) {
        const {openSlit:f,seam}=p;
        // A torn, stepped opening with two different grip points. The outer
        // ends flex less than the centre when she pulls the glass apart.
        const width=seam*(419+124*f);
        const edge=(u,s)=>{
            const arch=Math.max(0,1-Math.abs(u)**2.4);
            const bow=1+.14*Math.cos(4*u+1.4*s+t*.66);
            const depth=s<0?166:161;
            return [627+u*width,691-u*19+arch*(s*(4+f*depth*bow)+3*Math.sin(13*u+2*t))];
        };
        const points=[];
        let shards='';
        for(const s of [-1,1]) {
            for(let i=0;i<33;i++) {
                const u=s*(1-i/16);
                const [x,y]=edge(u,s);
                const tooth=(i%3===0 ? -8:3)*seam;
                if (i && i%4===0) points.push([x+s*14,y-s*tooth],[x-s*12,y-s*tooth]);
                points.push([x,y+s*tooth]);
                if (!i || i===32) continue;
                const wave=Math.sin(t*5+i*4+s);
                const gap=s*(10+i*43%58+11*wave);
                const size=i%5===1 ? 9 : 2;
                const l=6+(i*19%86)*(1+.52*wave);
                shards+=opacity(.52+.3*wave,`<path d="M${x-l*.5} ${y+gap}h${l}v${size}h-${l}Z"/>`);
                if (i%4===1) shards+=`<rect x="${x} " y="${y+gap*1.73}" width="${size+4}" height="${size+4}"/>`;
            }
        }
        touch.style.opacity=ease(seam,0,.12);
        touch.style.clipPath=`polygon(${points.map(([x,y])=>x/12.54+'% '+y/12.54+'%').join(',')})`;
        const cut='M'+points.map(pt=>pt.join(' ')).join('L')+'Z';
        let art=opacity(.74,line(cut,4))+opacity(.22,line(cut,10))+shards;
        for (const s of [-1,1]) {
            const x=627+s*width, y=691-s*19;
            art+=line(`M${x-95*s} ${y}h${s*176}m${-s*113} ${-11*s}h${s*65}`,2);
            art+=star(x,y,.9+.14*Math.sin(t*4+s));
            const [gx,gy]=edge(s*.39,s);
            art+=fingers(gx,gy,.9+.065*f,s<0?169:-11,p.grips[s<0?0:1]);
        }
        return opacity(seam,art);
    }

    function side(p,left) {
        const x=left?18:1236, a=left?90:-90;
        const hands=fingers(x,365,.97,a,p.grips[0])+fingers(x,888,.97,a,p.grips[1],-1);
        return opacity(1-(p.dissolve||0),hands)+opacity(p.alarm||0,
            group(709,248,1,'<path d="M0 0L-64 -102L-27 -118ZM-42 32L-153 -4L-140 -39ZM39 -20L47 -99L76 -92Z"/>',-21));
    }
    function twin(p,t,node) {
        const u=p.dissolve;
        const strips=[];
        let noise='';
        for (let i=0;i<42;i++) {
            const n=(i*17%43)/43;
            const y=i*30;
            const length=100*clamp(1.37-1.42*u-n*.77);
            strips.push(`0% ${y/12.54}%,${length}% ${y/12.54}%,${length}% ${(y+30)/12.54}%,0% ${(y+30)/12.54}%`);
            if (u>0&&u<1) noise+=`<path d="M${n*640} ${y}h${90+190*Math.sin(t*14+n*6)}v${i%4?4:14}h${-90-190*Math.sin(t*14+n*6)}Z"/>`;
        }
        node.style.clipPath=u?`polygon(${strips.join(',')})`:'';
        return side(p,true)+opacity(Math.sin(u*Math.PI),noise);
    }

    function gravity(p,t) {
        const slip=ease(t,2.23,2.53)-ease(t,2.7,3.04);
        let art=opacity(.86,line('M-150 0H1404',4)+star(57,0)+star(1197,0))+
            fingers(388,5,1.08,0,p.grips[0])+fingers(866,5,1.08,0,p.grips[1],-1);
        art+=opacity(slip,group(383,92,1,line('M0 0l-58 71M40 11l-19 80M-27 -40l-78 24',11)));
        art+=opacity(Math.sin(p.fall*Math.PI),dots(18,i=>{
            const x=115+i*61;
            return line(`M${x} ${(t*1060+i*359)%931}v${78+i*33%264}`,i%3+2);
        }));
        const drop='<path d="M0 0Q-10 42 -27 65C-59 121 34 133 28 72Q24 46 0 0Z" fill="#fff" stroke="#060609" stroke-width="8"/>';
        return art+opacity(p.shame,group(985,237+51*p.shame,.9,drop,11));
    }
    function sleep(p,t) {
        const bar=`<rect x="35" y="936" width="1184" height="116" rx="33" fill="#1e1e26" stroke="#b6b7c2" stroke-width="3"/>
            <g fill="#a3a2aa"><circle cx="97" cy="994" r="13"/><circle cx="142" cy="994" r="13"/><circle cx="187" cy="994" r="13"/></g>
            <text font-family="Baskerville,serif" text-anchor="middle" x="627" y="1011" font-size="55">The west tower</text>
            ${line('M1133 970h37v53l-18-11-19 11ZM1010 995h64m-50 -19h34m-34 38h34',4)}`;
        const zzz=dots(3,i=>{
            const u=(t/2.5+i/3)%1;
            return opacity(Math.sin(u*Math.PI)*p.asleep,
                group(1002+u*166,498-u*338,.54+u*.88,line('M-29 -22H29L-29 33H32',9),26-41*u));
        });
        return bar+zzz+fingers(324,938,1,0,p.grips[0])+fingers(929,938,1,0,p.grips[1],-1);
    }
    function thief(p,t,input) {
        const a=p.wrist*Math.PI/180;
        const x=p.handX+(-86*Math.cos(a)+91*Math.sin(a))*p.handSize;
        const y=p.handY+(-86*Math.sin(a)-91*Math.cos(a))*p.handSize;
        const start=input.from||[208,387],end=input.to||[107,433];
        const away=t>=4.56;
        const f=away?ease(t,4.56,5.37):1-ease(t,.56,1.55);
        const [tx,ty]=away?end:start;
        const px=mix(x,tx,f),py=mix(y,ty,f)-Math.sin(f*Math.PI)*(away?294:187);
        const spin=away?f*360:0;
        const ghost='<path d="M-66 -111L56 -12L-1 -9L29 54L-4 69L-32 6L-72 47Z" fill="#fff" stroke="#090910" stroke-width="8"/>'+
            '<path d="M-55 -85L29 -21L-15 -18L14 49L2 54L-29 -12L-60 17Z" fill="#12131b"/>';
        const tail=dots(6,i=>{
            const k=(i+1)*.025*Math.sin(f*Math.PI)*(away?-1:1);
            return opacity(Math.sin(f*Math.PI)*.17,group(px+k*(tx-x),py+k*(ty-y),.86,ghost,spin));
        });
        return opacity(ease(t,.29,.72)-ease(t,5.34,5.68),
            tail+group(px,py,1-.56*f,ghost,spin+p.wrist*(1-f)))
            +opacity(ease(t,1.56,1.64)-ease(t,1.68,1.96),flash(x-102,y-127,t,.62))
            +rings(tx,ty,t-5.31);
    }
    function key(p,t) {
        const {turn,door,twist}=p;
        // The lock becomes the left jamb. The doorway opens out from under
        // her glove, with the same pointed arch as the pin in her hair.
        const arch='M1096 1200V523Q1096 295 1380 163Q1664 295 1664 523V1200Z';
        const night=dots(21,i=>opacity(.66+.26*Math.sin(i+3*t),star(1161+i*113%435,419+i*367%703,.22+i%3*.15)));
        const frame=`<path d="${arch}" fill="#030306" stroke="#fff" stroke-width="8"/>
            ${line('M1117 1200V524Q1117 318 1380 186Q1643 318 1643 524V1200M1061 1200H1705M1038 1220H1731',3)}
            ${line('M1071 1135V523Q1071 275 1380 131Q1689 275 1689 523V1135',2)}
            ${star(1380,150,3.8)+star(1095,526,1.8)+star(1664,526,1.8)+night}`;
        const handle=group(1175,805,1,circle(0,0,85,5)+circle(0,0,99)+
            '<path d="M-12 0a25 25 0 1 1 24 0l11 51h-46Z" fill="#060609" stroke="white" stroke-width="5"/>',twist*25);
        return opacity(door,`<g transform="translate(${1096*(1-door)} 0) scale(${door} 1)">${frame}</g>`)
            +opacity(turn*(1-door),handle)+opacity(twist,flash(1174,794,t,1.7));
    }

    function draw(id,p,input,touch,back,front) {
        const t=p.clock;
        let art='', behind='';
        switch(id) {
        case 'breach': art=breach(p,t,touch); break;
        case 'caught': case 'duplicate': art=side(p,false); break;
        case 'gravity':
            touch.style.setProperty('--drop',p.fall*.88);
            touch.style.setProperty('--fall-offset',Math.max(0,p.peekY+.155));
            art=gravity(p,t); break;
        case 'sleep': art=sleep(p,t); break;
        case 'knock': {
            touch.parentNode.style.setProperty('--zoom',p.zoom);
            for (const at of p.taps) art+=rings(881,617,t-at);
            if (input.reply) {
                const [x,y]=input.reply;
                art+=rings(x,y,t-input.tapAt)+opacity(ease(t,5.51,5.75)-ease(t,6.14,6.52),flash(x,y,t,1.1));
            }
            break;
        }
        case 'thief': art=thief(p,t,input); break;
        case 'key':
            behind=key(p,t);
            touch.style.transform=`translate(${p.escape*56}%,-${p.escape*7}%) scale(${1-p.escape*.91}) rotate(${-8*p.escape}deg)`;
            touch.style.opacity=1-ease(p.escape,.7,1);
            art=opacity(ease(t,1.54,1.68)-ease(t,1.75,2.1),flash(980,566,t,.93));
            break;
        }
        if (behind || back.firstChild) back.innerHTML=behind;
        if (art || front.firstChild) front.innerHTML=art;
    }
    return {draw,twin};
})();
