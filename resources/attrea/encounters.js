// Choreography in seconds. Screen effects and the motion3 exporter sample
// the same takes. Inputs can end the wait at a cue without a second clock.
const Encounters=(()=>{
    const motion=typeof module==='undefined' ? Motion : require('./live/motion');
    const {ease,clamp}=motion;
    const takes=[
        {id:'breach',title:'Screen breach',duration:8,hold:3.34},
        {id:'caught',title:'Caught watching',duration:8,hold:2.1},
        {id:'knock',title:'Knocking on glass',duration:8,hold:1.67},
        {id:'thief',title:'Cursor thief',duration:7,hold:3.25},
        {id:'gravity',title:'Gravity failure',duration:8,hold:1.95},
        {id:'sleep',title:'Sleeping on the toolbar',duration:10,hold:5.24},
        {id:'duplicate',title:'The duplicate',duration:7,hold:3.02},
        {id:'key',title:'The missing key',duration:11,hold:6.14}
    ];
    const byId=id=>takes.find(t=>t.id===id);
    const mix=(a,b,f)=>a+(b-a)*f;
    const scatter=(n,speed)=>Math.sin(Math.max(n,0)*speed)*Math.exp(-Math.max(n,0)*3);

    function cues(id,t,input={},copy=false) {
        const rise=(a,b)=>ease(t,a,b);
        const beat=(a,b,c,d)=>rise(a,b)-rise(c,d);
        const blink=a=>beat(a,a+.074,a+.12,a+.252);
        const look=(x,y)=>(x+(y-x)*rise(3.12,3.37));
        const p={yaw:0,pitch:0,gazeX:0,gazeY:0,roll:0,lean:0,blink:0,smile:0,brow:0,
            hand:0,keyOff:0,peekX:0,peekY:0,angle:0};
        switch (id) {
        case 'breach': {
            const open=beat(.97,2.26,6.12,6.96);
            const search=beat(1.34,1.79,4.62,5.08);
            const pull=beat(.92,1.45,1.54,2.35);
            const flinch=beat(5.5,5.65,5.84,6.33);
            const {aimX=0,aimY=0}=input;
            return {...p,openSlit:open+.078*scatter(t-2.08,9),
                seam:beat(0,.71,7.03,7.69),grips:[beat(.43,.88,6.88,7.26),beat(.62,1.03,6.72,7.16)],
                peekY:.108*(1-open)-.022*pull+.026*flinch,
                gazeX:search*look(-.9,.84)+open*(1-search)*aimX,
                gazeY:.26*search-.68*pull-.54*flinch+open*(1-search)*aimY,
                yaw:search*mix(-.58,.69,rise(3.36,3.95))+.32*aimX*(1-search),
                pitch:.18*search-.29*flinch,roll:-2.3+6*rise(2.78,4.31)-3.4*flinch,
                brow:.77*search,alert:.67*open-.49*beat(4.44,4.88,5.48,5.59),
                blink:Math.max(blink(2.76),blink(4.42),1-open),wink:beat(5.15,5.29,5.48,5.63),
                smile:.76*beat(4.35,4.92,5.8,6.39),lean:.52*open};
        }
        case 'caught': {
            const out=beat(.12,1.15,3.49,3.88);
            const shock=beat(3,3.12,3.6,3.96);
            const back=beat(5.42,6.46,7.22,7.94);
            const hide=rise(3.49,3.88);
            return {...p,peekX:1.14-.845*out-.63*back+.021*shock,
                peekY:-.063*out+.08*back,angle:-49-6*out+26*back+6*shock,
                roll:-3*out+3*shock,gazeX:-.68*out-.48*back,gazeY:-.56*out-.21*shock,
                yaw:-.26*out+.38*shock,alert:shock,pitch:-.57*shock,brow:.34*out,
                blink:blink(1.32)+blink(6.78),smile:.5*out*(1-shock),round:shock,open:.85*shock,
                grips:[beat(.05,.46,3.63,3.91)+back,beat(.21,.56,3.45,3.78)],
                alarm:shock*(1-hide)};
        }
        case 'knock': {
            const close=beat(.01,.95,6.98,7.88);
            const lift=beat(.49,1.01,2.14,2.99);
            const taps=[1.17,1.66];
            const tap=taps.reduce((s,a)=>s+beat(a-.17,a,a+.036,a+.21),0);
            const listen=beat(2.37,3.1,5.5,5.92);
            const answer=input.answered ? rise(5.5,5.9) : 0;
            const surprise=answer*(1-rise(6,6.35));
            const shrug=input.answered ? 0 : beat(5.5,6.2,6.93,7.65);
            return {...p,zoom:.73+.27*close,peekY:.3*(1-close),taps,
                hand:beat(.35,.68,2.47,2.84),handX:985+64*(1-lift)-18*tap,
                handY:1220-374*lift-22*tap,handSize:1+.18*lift+.37*tap,
                wrist:11*lift-19*tap,grip:0,
                gazeX:.65*beat(.5,.94,1.7,2.2)+.55*shrug, gazeY:.33*lift+.66*shrug,
                yaw:.41*lift-.24*listen,pitch:.16*lift-.6*surprise+.45*shrug,
                roll:-3*lift+7*listen-6*surprise,brow:listen,alert:.29*tap+.82*surprise,
                smile:.35*close+.62*answer,blink:blink(2.24)+blink(4.34)+.84*shrug,
                wink:input.answered?beat(6.23,6.36,6.64,6.89):0,open:.65*surprise,round:surprise};
        }
        case 'thief': {
            const lift=beat(.43,1.54,4.85,5.64);
            const study=beat(1.57,2.36,3.95,4.54);
            const toss=beat(4.24,4.58,4.67,5.21);
            const caught=beat(1.49,1.64,1.71,2.26);
            const glide=beat(.03,.72,6.28,7);
            return {...p,peekY:.57*(1-glide),hand:beat(.49,.92,5.2,5.52),
                handX:1051+9*study-94*toss+19*caught,
                handY:1210-305*lift-14*study-163*toss+35*caught,
                handSize:1+.25*toss,grip:t>=1.55 && t<4.56 ? 1 : 2,
                wrist:8-17*study+14*study*Math.sin(t*5)-18*toss,
                gazeX:.95*lift-.88*beat(4.51,4.8,5.55,5.91),gazeY:.56*lift-.06*study-.85*toss,
                yaw:.74*study-.51*toss,pitch:-.52*toss+.25*lift-.31*study,lean:.22*toss,
                roll:5*study-6*toss+2*caught,alert:.83*caught+.64*study,
                open:.62*caught+.34*study,round:caught+.85*study,smile:beat(4.2,4.69,5.98,6.6),
                blink:blink(1.14)+blink(3.64),wink:beat(5.38,5.52,5.78,6.04)};
        }
        case 'gravity': {
            const drop=rise(.13,1.12);
            const slip=beat(2.03,2.37,2.54,2.81);
            const fall=clamp((t-2.65)/.91)**2;
            const back=beat(4.16,5.38,7.18,7.95);
            const shame=beat(5.25,5.77,6.78,7.23);
            const panic=beat(2.29,2.47,3.44,3.69);
            const enter=-1.12+.929*drop+.055*scatter(t-.98,9)+.069*slip;
            return {...p,fall:t<3.86 ? fall : 0,shame,
                peekY:t<3.86?enter+1.35*fall:-1.12+.804*back+.036*scatter(t-5.22,8),
                angle:180-5*drop+8*scatter(t-.84,7)+10*slip-41*fall+37*rise(3.8,4.14)-6*shame,
                gazeY:-.55+.97*slip-.37*panic+.5*shame,gazeX:-.64*slip+.86*shame,
                roll:-3*drop+7*slip+6*shame,yaw:.67*shame,pitch:-.36*drop+.51*panic,
                smile:.62*beat(.41,.98,2.05,2.22)+.59*shame,brow:.42*slip,alert:panic,
                blink:blink(1.56)+blink(5.46)+.94*beat(6.02,6.26,6.49,6.66),open:.99*panic,round:panic,
                grips:[beat(.02,.38,2.05,2.34)+back,beat(.19,.52,2.52,2.78)+back]};
        }
        case 'sleep': {
            const up=beat(.01,.98,9.23,9.99);
            const nod=beat(1.25,2.07,2.15,2.49);
            const asleep=beat(2.58,3.76,7,7.36);
            const wake=beat(7,7.21,7.51,7.94);
            return {...p,asleep,peekY:.7*(1-up)-.043*up+.073*asleep+.036*nod-.046*wake,
                pitch:.42*up+.46*nod-.95*wake,yaw:-.31*up+.33*asleep,gazeY:.7*up-.8*wake,
                roll:-3+8*asleep-6*wake+2*nod,blink:Math.max(.88*nod,asleep,blink(7.84),blink(8.13)),
                smile:.39*asleep+.66*beat(8.32,8.64,9.25,9.7),open:.49*nod+.5*wake,
                round:nod+wake,alert:wake,grips:[beat(.08,.56,9.26,9.74),beat(.23,.71,9.44,9.91)]};
        }
        case 'duplicate': {
            const side=copy?-1:1;
            const start=copy?.7:.06;
            const out=beat(start,start+1.12,4.85,5.51);
            const recoil=beat(1.95,2.14,2.27,2.78);
            const suspect=beat(2.48,2.89,4.17,4.62);
            const double=copy?0:beat(5.72,6.11,6.41,6.98);
            const late=copy?.36:0;
            const notice=beat(1.75+late,1.97+late,4.4,4.95);
            return {...p,peekX:side*(1.12-.897*out+.096*recoil-.034*suspect-.749*double),
                peekY:.02*side-.039*suspect,angle:side*(-48+9*suspect-7*recoil+6*double),
                yaw:-side*.52*notice,roll:side*(5*recoil-6*suspect),
                gazeX:-side*(.91*notice+.64*double),gazeY:-.56*notice+.16*side,
                alert:.82*recoil+.78*beat(4.41,4.55,4.97,5.13),angry:.72*suspect,
                brow:.61*notice,blink:blink(3.21+late),smile:.58*out*(1-notice),
                grips:[beat(start,start+.26,5,5.48)+double,beat(start+.2,start+.47,4.71,5.19)],
                dissolve:copy?rise(4.54,5.24):0};
        }
        case 'key': {
            const up=beat(.04,.77,8.48,9.37);
            const lift=beat(.73,1.56,4.48,5.21);
            const pull=beat(1.62,2.34,4.51,5.18);
            const turn=beat(2.39,3.18,4.05,4.48);
            const twist=beat(3.31,3.63,3.97,4.33);
            const door=beat(3.64,4.86,9.13,10.48);
            const speak=beat(4.94,5.27,7.88,8.3);
            const escape=rise(8.13,9.25);
            const hush=beat(7.46,7.88,8.21,8.52);
            const aside=beat(1.06,1.4,4.92,5.38)+rise(7.99,8.43);
            const jaw=motion.pose('talk',(t-5)%1.81);
            return {...p,door,speak,escape,turn,twist,
                peekY:.36*(1-up),peekX:.094*escape,
                hand:beat(.65,1.03,4.73,5.05),handX:1059-11*turn-102*pull*(1-turn)-34*twist,
                handY:1180-549*lift+240*pull+116*turn-31*twist,handSize:1+.16*pull,
                grip:t<1.38 || t>=4.21 ? 2 : 1,keyOff:t>=1.55 && t<9.72 ? 1 : 0,
                wrist:4*pull-12*turn+13*twist,keyTurn:-90*turn+12*pull*(1-turn),
                yaw:.78*aside,pitch:-.42*lift+.77*pull-.52*escape,
                gazeX:.97*aside,gazeY:-.63*lift+1.1*pull-.4*escape,
                brow:.7*turn+.53*hush,roll:4.7*aside-4*speak,alert:.46*twist,
                smile:.55*speak+.34*hush,open:jaw.open*speak*.75,round:jaw.round*speak*.62,
                wink:hush,blink:blink(.96)+blink(2.29)+blink(4.91)+blink(6.72)};
        }
        default: throw Error('Unknown encounter '+id);
        }
    }

    function sample(id,t,input,copy) {
        const at=s=>motion.pose('showreel',s,s,{},()=>cues(id,Math.max(0,s),input,copy));
        return motion.follow(at(t),at(t-.11),at(t-.23),t);
    }
    return {takes,byId,sample,mix};
})();
if (typeof module!=='undefined') module.exports=Encounters;
