// Cubism keyforms in PSD coordinates. The parent of a mesh moves its
// local coordinate system, so gaze stays relative to the turning face.
const peek = require('../peek');
const hands = require('../hands');
const unit = [-1,0,1];
const angles = [-30,0,30];
const lids = [0,.055,.12,.55,1];
const parameters = [
    ['AngleX','Head turn',angles], ['AngleY','Chin lift',angles], ['AngleZ','Tilt',angles],
    ['EyeBallX','Look across'], ['EyeBallY','Look up'],
    ['EyeLOpen','Left eyelid',lids,1], ['EyeROpen','Right eyelid',lids,1],
    ['BrowLY','Left brow'], ['BrowRY','Right brow'],
    ['MouthOpenY','Speech',[0,.25,.6,1]], ['MouthForm','Smile'],
    ['Breath','Breathing',[0,.5,1],.5],
    ['PeekX','Window offset X',[-1.2,0,1.2]], ['PeekY','Window offset Y',[-1.2,0,1.2]],
    ['PeekAngle','Lean and inversion',Array.from({length:19},(_,i)=>(i-5)*15)],
    ['Shock','Wide eyes',[0,1]], ['KeyOff','Unhook pendant',[0,1]],
    ['Hand','Raise sleeve',[0,1]], ['HandX','Wrist across',[-650,0,350]],
    ['HandY','Wrist down',[-480,0,760]], ['HandSize','Reach toward glass',[.6,1,1.65],1],
    ['Forearm','Elbow',[-75,-50,-25,0,25,50,75]], ['Reach','Sleeve length',[.1,1,2.4],1],
    ['Wrist','Wrist angle',[-90,-60,-30,0,30,60,90]],
    ['Grip','Knock, pinch, release',[0,.99,1,1.99,2]],
    ['KeyTurn','Turn loose key',[-90,-60,-30,0,30,60,90]],
    ['HairFront','Lightning fringe'], ['HairSide','Bob and pixels'], ['HairBack','Key chain']
].map(([key,name,keys=unit,rest=0])=>({id:'Param'+key,name,keys,rest}));

function grid([left,top,width,height],cols,rows) {
    const points=[], triangles=[];
    for (let j=0;j<=rows;j++) for (let i=0;i<=cols;i++) {
        const n=points.length;
        points.push([left+i*width/cols,top+j*height/rows]);
        if (j<rows && i<cols) {
            triangles.push(n,n+cols+1,n+1,n+1,n+cols+1,n+cols+2);
        }
    }
    return {points,triangles,cols,rows};
}
function rotate(x,y,cx,cy,angle) {
    const a=angle*Math.PI/180, c=Math.cos(a), s=Math.sin(a);
    return [cx+c*(x-cx)-s*(y-cy),cy+s*(x-cx)+c*(y-cy)];
}

function geometry(parts) {
    const warps=[],meshes=[];
    function warp(id,parent,box,cols,rows,bind,shape,opacity) {
        warps.push({id,parent,box,...grid(box,cols,rows),bind,shape,opacity});
    }
    const label=name=>name.replaceAll('-','_');
    function mesh(name,parent,cols,rows,bind=[],shape=(x,y)=>[x,y],opacity) {
        const {box,tx,ty,clipTo}=parts.get(name);
        meshes.push({id:label(name),name,parent,...grid(box,cols,rows),tx,ty,
            bind,shape,opacity,clip:clipTo && label(clipTo)});
    }

    // Keep the hem on the canvas as the shoulders rise. The upper head plane
    // turns with the bangs. The features travel farther across the cheek.
    const head=[0,0,1254,1050];
    const stage=[-270,-270,1794,1794];
    warp('Entrance',null,stage,2,2,['ParamPeekX','ParamPeekY'],
        (x,y,u,v)=>[x+1254*u,y+1254*v]);
    warp('Lean','Entrance',stage,2,2,['ParamPeekAngle'],(x,y,a)=>{
        const k=peek.scale(a);
        return rotate(627+k*(x-627),627+k*(y-627),627,627,a);
    });
    warp('Chest','Lean',[-110,-80,1474,1334],12,14,['ParamBreath'],(x,y,v)=>{
        const lift=(v*2-1)*Math.min(1,Math.max(0,(1254-y)/260));
        return [x+.017*(x-627)*lift*Math.max(0,y-640)/540,y-11*lift];
    });
    warp('NeckTilt','Chest',head,3,3,['ParamAngleZ'],
        (x,y,z)=>rotate(x,y,608,804,z*.245));
    warp('HeadTurn','NeckTilt',head,16,14,['ParamAngleX','ParamAngleY'],(x,y,a,b)=>{
        const f=Math.exp(-(((x-615)/430)**2+((y-680)/420)**2));
        return [x+(9+17*f)*a/30-.018*(x-625)*(a/30)**2,
            y-(14+10*f)*b/30+.011*(x-627)*a/30];
    });
    warp('Features','HeadTurn',[200,390,800,550],12,8,['ParamAngleX','ParamAngleY'],(x,y,a,b)=>{
        const u=(x-610)/370;
        return [x+(18-8*u*u)*a/30,y-11*b/30];
    });
    warp('Shoulder','Chest',stage,3,3,['ParamPeekAngle'],(x,y,a)=>
        rotate(x,y,627,660,peek.gravity(a).shoulder));
    mesh('Cape','Shoulder',15,12);
    mesh('Collar','Shoulder',12,7,['ParamAngleX'],(x,y,a)=>[x+4*a/30,y]);
    mesh('Neck','Shoulder',6,5);
    for(const [name,cx] of [['Left-trail',444],['Right-trail',790]]) {
        mesh(name,'HeadTurn',12,12,['ParamHairSide','ParamPeekAngle'],(x,y,v,a)=>{
            const {bob,spread}=peek.gravity(a);
            return rotate(x,y,cx,472,v*4*Math.max(0,(y-450)/540)+bob+(cx<627?spread:-spread));
        });
    }
    mesh('Head','HeadTurn',14,14);
    mesh('Crown','HeadTurn',16,14,['ParamHairFront'],(x,y,v)=>
        [x+v*Math.max(0,535-y)*.012,y]);
    // Attrea's left is screen right. Collapse the aperture around a crease,
    // leaving the iris round underneath. The closed stroke is a separate cut.
    for(const [name,id,cx,cy,dir] of [['Near','L',699,684,1],['Far','R',473,709,-1]]) {
        const lid='ParamEye'+id+'Open', brow='ParamBrow'+id+'Y';
        const show=v=>v<.10 ? 0 : 1;
        const crease=(x,y,v,k,shock)=>{
            const f=Math.max(0,-k);
            const line=cy+16-dir*.12*(x-cx);
            const open=Math.max(.012,v)*(1-.3*f+.18*shock);
            return rotate(x,line+(y-line)*open+18*f,cx,cy,-dir*f*14);
        };
        mesh(name+'-sclera','Features',12,9,[lid,brow,'ParamShock'],crease,show);
        mesh(name+'-iris','Features',4,7,['ParamEyeBallX','ParamEyeBallY','ParamShock'],
            (x,y,a,b,s)=>[x+(dir>0?34:22)*a-.26*s*(x-cx),y-20*b-.24*s*(y-cy)]);
        mesh(name+'-lash','Features',15,9,[lid,brow,'ParamShock'],crease,show);
        mesh(name+'-lash-Closed','Features',15,6,[lid,brow],
            (x,y,v,k)=>[x,y-9*k],v=>1-show(v));
        mesh(name+'-brow','Features',9,4,[brow],
            (x,y,k)=>rotate(x,y-33*k,cx,cy-102,dir*22*Math.min(0,k)));
    }
    mesh('Freckles','Features',3,3);

    // One continuous white mouth. Flatten the painted open vowel along the
    // tilted smile for a resting lip. Preserve its corners on speech shapes.
    mesh('Mouth-Open','Features',26,10,['ParamMouthOpenY','ParamMouthForm'],(x,y,gap,smile)=>{
        const u=(x-612.6)/57.6;
        const happy=Math.max(0,smile), worried=Math.max(0,-smile);
        const round=gap*worried;
        const width=.68+.32*gap+.50*happy-.15*worried-.37*round;
        const shut=834.5+.22*(y-845)-15.75*u-9.2*u*u;
        const mood=(16-34*u*u-5*u)*happy+(29*u*u+12*u-19)*worried;
        return [612.6+(x-612.6)*width,shut+(y-shut)*gap+mood*(1-round)+round*13*u];
    });
    mesh('Fringe','HeadTurn',10,16,['ParamHairFront','ParamPeekAngle'],(x,y,k,a)=>{
        const {bob,spread}=peek.gravity(a);
        return rotate(x,y,624,431,k*3.4*Math.max(0,(y-415)/405)+.64*bob+.75*spread);
    });
    mesh('Keep','HeadTurn',7,6);
    warp('Clasp','HeadTurn',[740,288,500,680],2,2,['ParamKeyOff'],(x,y)=>[x,y],v=>1-v);
    mesh('Key','Clasp',6,9,['ParamHairBack','ParamAngleZ','ParamPeekAngle'],(x,y,k,z,a)=>
        rotate(x,y,960,476,10*k-z*.18+peek.gravity(a).key));
    for (const [part,dir] of [['North',0],['West',-1],['East',1]]) {
        mesh(part+'-pixels','HeadTurn',4,6,['ParamHairSide','ParamBreath'],
            (x,y,k,v)=>[x+14*k+dir*6*(2*v-1),y+9*(2*v-1)*(dir||1)]);
    }
    mesh('Star','Shoulder',8,6,['ParamAngleZ'],(x,y,z)=>rotate(x,y,550,1062,z*.09));
    // The wrist is the common seam. Rotate the forearm about that point
    // and let the hand foreshorten without stretching the clover on the key.
    const {x:wx,y:wy,pin:[px,py]}=hands;
    const glove=[480,295,936,975];
    warp('Arm','Lean',stage,2,2,['ParamHand','ParamHandX','ParamHandY'],
        (x,y,on,u,v)=>[x+u,y+v],on=>on);
    warp('Wrist','Arm',glove,2,2,['ParamWrist','ParamHandSize'],(x,y,a,k)=>
        rotate(wx+(x-wx)*k,wy+(y-wy)*k,wx,wy,a));
    mesh('Sleeve-Hand','Arm',4,7,['ParamForearm','ParamReach'],(x,y,a,k)=>
        rotate(x,wy+(y-wy)*k,wx,wy,a));
    for(const [i,name] of hands.names.slice(1,4).entries()) {
        mesh(name+'-Hand','Wrist',4,4,['ParamGrip'],undefined,g=>Number(Math.floor(g)===i));
    }
    mesh('LooseKey-Hand','Wrist',4,6,['ParamKeyTurn','ParamKeyOff','ParamGrip'],(x,y,a)=>
        rotate(x,y,wx+px,wy+py,a),(_,off,grip)=>off*Number(Math.floor(grip)===1));
    return {warps,meshes,parameters,canvas:[627,627,1254,1254]};
}
module.exports={geometry,parameters};
