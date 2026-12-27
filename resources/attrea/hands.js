// The elbow stays low in the cape. The cuff follows the forearm, while
// the palm and the key can turn independently around the wrist and thumb.
const Hands=(()=>{
    const x=950, y=775, length=385;
    const pin=[-86,-91];
    const names=['Sleeve','Knock','Pinch','Release','LooseKey'];
    function joints(p) {
        const {handX=x,handY=y,handSize=1}=p;
        const dx=1025-handX,dy=1254-handY;
        return {handX,handY,handSize,reach:Math.hypot(dx,dy)/length,
            arm:-Math.atan2(dx,dy)*180/Math.PI};
    }

    function parameters(p) {
        const {handX,handY,handSize,reach,arm}=joints(p);
        return {
            ParamShock:p.alert || 0, ParamKeyOff:p.keyOff || 0,
            ParamHand:p.hand || 0, ParamHandX:handX-x, ParamHandY:handY-y,
            ParamHandSize:handSize, ParamForearm:p.hand ? arm : 0, ParamReach:p.hand ? reach : 1,
            ParamWrist:p.wrist || 0, ParamGrip:p.grip || 0, ParamKeyTurn:p.keyTurn || 0
        };
    }

    function artwork({move,turn,scale,path},key) {
        const ink='#060609', white='#fff', gray='#b6b8c5';
        const paint=(d,c=white,w=9)=>`<path fill="${c}" stroke="${ink}" stroke-width="${w}" stroke-linejoin="round" d="${d}"/>`;
        const shade=d=>path(d,gray);
        const sleeve=path('M-65 -24L63 -24L88 39L73 68Q134 219 117 386L-115 386Q-134 221 -77 69L-92 35Z',gray)
            +path('M-60 -18L59 -18L81 35L66 68Q126 226 109 385H-108Q-127 223 -71 68L-85 36Z',ink)
            +path('M-72 28L-58 -6L-43 -6L-43 13L-23 13L-23 -5H-8V13H12V-5H28V13H48V-5H57L70 28L66 45L-67 45Z',white)
            +path('M-66 59L62 59L-46 70L-84 267ZM72 94L104 300L60 217Z','#656775')
            +path('M-2 75Q2 118 36 122Q0 130 -4 172Q-7 130 -41 124Q-7 116 -2 75',white);
        // Foreshortened fist. The pair of high knuckles touch the glass.
        const fist=paint('M-57 -8L-84 -32Q-128 -38 -119 -89L-106 -135Q-95 -175 -60 -157Q-34 -188 -4 -161Q25 -170 41 -136Q78 -136 82 -96L74 -34L51 -7Q-5 10 -57 -8Z')
            +shade('M-106 -67L-49 -76L-5 -80L43 -75L74 -100L68 -38L47 -11Q-6 3 -54 -13Z')
            +paint('M-116 -94Q-109 -154 -98 -155Q-69 -172 -59 -139L-64 -92Q-90 -69 -116 -94Z')
            +paint('M-65 -99L-59 -149Q-38 -182 -10 -157L-8 -100Q-34 -77 -65 -99Z')
            +paint('M-8 -98L-9 -154Q29 -174 42 -137L43 -98Q22 -76 -8 -98Z')
            +paint('M43 -93L42 -136Q90 -134 78 -83Q56 -69 43 -93Z')
            +paint('M-84 -32Q-127 -35 -120 -82Q-118 -101 -102 -94L-55 -76Q-38 -61 -56 -44L-80 -54',white,8);
        const palm=paint('M-55 -5L-97 -64Q-105 -120 -39 -134Q31 -147 68 -88Q90 -46 53 -5Q-4 12 -55 -5Z')
            +shade('M-57 -46Q10 -17 68 -71Q79 -36 50 -11Q-7 4 -51 -10Z');
        const curl=paint('M-44 -95Q-48 -141 -19 -148Q10 -150 13 -121L7 -82Q-9 -59 -34 -73Z')
            +paint('M5 -85L12 -121Q34 -145 53 -119L48 -78Q38 -56 13 -64Z')
            +paint('M44 -67L52 -104Q87 -110 77 -65Q66 -40 44 -54Z');
        const pinch=palm+paint('M-66 -109L-107 -110Q-119 -138 -87 -150L-43 -159Q-12 -159 -8 -127L-24 -80Z')
            +curl+paint('M-69 -24Q-90 -32 -111 -79Q-112 -101 -84 -104Q-66 -100 -62 -75Q-31 -77 -22 -54',white,9)
            +shade('M-61 -65L-44 -65L-65 -48L-86 -71Z');
        const release=palm+paint('M-42 -86L-155 -138Q-180 -154 -161 -171Q-152 -182 -129 -173L-15 -131')
            +paint('M-19 -126L-98 -181Q-117 -213 -84 -212L9 -153L20 -103')
            +paint('M6 -110L-36 -186Q-41 -217 -16 -208L47 -143L49 -104')
            +paint('M47 -86L40 -160Q56 -184 71 -161L79 -91L69 -52')
            +paint('M-55 -8L-138 -62Q-169 -89 -138 -100L-84 -78Q-42 -83 -37 -54')
            +shade('M-52 -15L-117 -59L-61 -37L-17 -33Z');
        // Use the pendant's original silhouette. A white rim lets it read
        // equally well against the dark sky and against the silver bob.
        const token=`<g transform="translate(${pin.join(' ')}) scale(.98) translate(-997 -506)" stroke="#fff" stroke-width="8" paint-order="stroke">${key}</g>`;
        const art=[sleeve,fist,pinch,release,token];
        return (add,p)=>{
            if (p.hand===undefined && !p.handSheet) return;
            const {handX,handY,handSize,arm,reach}=joints(p);
            const base=move(handX,handY);
            const wrist=base+turn(p.wrist||0,0,0)+scale(handSize,handSize,0,0);
            const transforms=[base+turn(arm,0,0)+scale(1,reach,0,0),wrist,wrist,wrist,wrist+turn(p.keyTurn||0,...pin)];
            names.forEach((name,i)=>{
                const visible=i===0 || (i===4 ? p.keyOff && p.grip===1 : i-1===(p.grip||0));
                if (p.handSheet) add(name,move(x,y),art[i]);
                else add(name,transforms[i],`<g opacity="${visible?p.hand:0}">${art[i]}</g>`);
            });
        };
    }
    return {x,y,pin,names,parameters,artwork};
})();
if (typeof module!=='undefined') module.exports=Hands;
