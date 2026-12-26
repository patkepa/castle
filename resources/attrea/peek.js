// The same eight-second takes drive the interactive actor and motion3 clips.
// Positions are fractions of the square model canvas. Keep the edges outside
// the mask while changing orientation between takes.
const Peek = (() => {
    const motion = typeof module === 'undefined' ? Motion : require('./live/motion');
    const {ease} = motion;
    const edges = ['sill','left','right','ceiling'];
    const duration = 8;
    const hold = 2.45;
    function cues(edge,t) {
        const rise = (from,to)=>ease(t,from,to);
        const beat = (a,b,c,d)=>rise(a,b)-rise(c,d);
        const blink = at=>beat(at,at+.075,at+.12,at+.24);
        const settle = (at,rate)=>{
            const age=Math.max(0,t-at);
            return Math.sin(age*rate)*Math.exp(-age*2.35);
        };
        const release=rise(6.5,7.23);
        const look=beat(1.33,1.56,2,2.4);
        const listen=beat(3.08,3.54,4.35,4.94);
        const glance=beat(5.35,5.51,5.91,6.32);
        const pose={
            peekX:0,peekY:0,angle:0,blink:blink(2.83)+blink(5.13),
            brow:.62*look+.48*listen,smile:.3*listen,alert:0,roll:0,
            pitch:0,yaw:0,gazeX:0,gazeY:0
        };
        if (edge==='ceiling') {
            // Catch the ledge, drop, rebound, then let her swing beneath it.
            const drop=rise(.37,1.28);
            const bounce=settle(1.12,8.2);
            const swing=drop*Math.sin((t-1.25)*2.1)*Math.exp(-Math.max(t-1.25,0)*.46);
            pose.peekY=-1.12+.867*drop+.057*bounce+.034*listen-.025*glance-.87*release;
            pose.peekX=.058*swing-.023*listen;
            pose.angle=180-10*swing+4*listen;
            pose.pitch=-.35+.3*look;
            pose.gazeY=-.68+.46*look+.4*listen;
            pose.gazeX=.52*look-.62*glance;
            pose.roll=2*swing+3*listen;
            pose.smile=.32+.56*listen;
            pose.wink=beat(3.61,3.73,3.98,4.2);
        } else if (edge==='sill') {
            pose.peekY=1.1-.73*rise(.25,1.26)-.023*settle(1.16,9)+.74*release-.026*listen;
            pose.roll=-3+5*listen;
            pose.gazeX=-.65*look+.61*glance;
            pose.gazeY=.31+.23*listen;
            pose.pitch=.23;
        } else {
            const left=edge==='left';
            const sign=left ? -1 : 1;
            // A tentative one-eye look on the left. On the right, a quick
            // double take and a slower lean around the corner.
            const start=left ? rise(.26,.94) : rise(.32,.84);
            const duck=left ? 0 : beat(.88,1.08,1.16,1.52);
            const lean=left ? rise(1.12,1.81) : rise(1.23,1.94);
            const reach=.68*start+.16*lean-.17*duck+.032*listen;
            pose.peekX=-sign*(1.14-reach+.84*release);
            pose.peekY=.006+.018*duck-.009*listen+.013*glance;
            pose.angle=sign*(59-11*lean+7*listen+5*release+4*settle(1.71,7));
            pose.gazeX=sign*(.39-.79*look-.55*glance);
            pose.gazeY=.24-.68*listen;
            pose.yaw=sign*(.28-.56*look);
            pose.pitch=.09+.32*glance;
            pose.roll=sign*(3-6*listen);
            pose.alert=.5*duck;
            pose.smile=.48*lean+.46*listen;
            if (!left) pose.wink=beat(4.05,4.19,4.38,4.61);
        }
        return pose;
    }

    // Hands overlap the window, while the model clips underneath it.
    function grip(edge,t,index) {
        const first=(edge==='right' ? 1 : 0)===index;
        const at=first ? .06 : .23;
        const release=first ? 7.19 : 6.98;
        return ease(t,at,at+.29)-ease(t,release,release+.29);
    }
    function sample(edge,t) {
        const at=s=>motion.pose('showreel',s,s,{},()=>cues(edge,s));
        return motion.follow(at(t),at(t-.11),at(t-.23),t);
    }
    function parameters(pose) {
        return {ParamPeekX:pose.peekX || 0,ParamPeekY:pose.peekY || 0,ParamPeekAngle:pose.angle || 0};
    }
    // A diagonal head needs a little more room for the corners of her hair.
    const scale=angle=>1-.16*Math.abs(Math.sin(angle*Math.PI/180));
    function gravity(angle=0) {
        const a=angle*Math.PI/180, inverted=(1-Math.cos(a))/2;
        return {
            key:-angle+24*inverted+13*Math.min(0,Math.sin(a)),
            bob:-4*Math.sin(a),spread:5*inverted,
            shoulder:31*Math.sin(a)
        };
    }
    function transform({angle=0,peekX=0,peekY=0}) {
        if (!angle && !peekX && !peekY) return '';
        return `translate(${627+peekX*1254} ${627+peekY*1254}) rotate(${angle}) scale(${scale(angle)}) translate(-627 -627)`;
    }
    return {edges,duration,hold,cues,grip,sample,parameters,scale,gravity,transform};
})();
if (typeof module!=='undefined') module.exports=Peek;
