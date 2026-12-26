// Rebuild the runtime from the clipped PSD using Merwath's portrait compiler.
const assert = require('node:assert/strict');
const {readFileSync,writeFileSync,mkdirSync} = require('node:fs');
const {join,resolve} = require('node:path');
const {geometry} = require('./rig.cjs');
const root = join(__dirname,'..');
const leaders = resolve(process.argv[2] || join(root,'../../../merwath'),'assets/leaders');
const {compile} = require(join(leaders,'extritto/moc.cjs'));
const {performanceFiles} = require(join(leaders,'studio/performance.cjs'));
const sharp = require(require.resolve('sharp',{paths:[leaders]}));
const {initializeCanvas,readPsd} = require(require.resolve('ag-psd',{paths:[leaders]}));
const atlas = 2048;
const runtime = join(root,'runtime');
const save = (file,data)=>writeFileSync(join(runtime,file),data);
const json = (file,data)=>save(file,JSON.stringify(data,null,2)+'\n');

// Keep the full resolution and the full height of masked eyes. The skyline
// tracks occupied columns, leaving transparent gutters for mip filtering.
async function pack() {
    initializeCanvas(undefined,(width,height)=>({
        width,height,data:new Uint8ClampedArray(width*height*4)
    }));
    const psd = readPsd(readFileSync(join(root,'attrea.psd')),{useImageData:true});
    const parts = new Map(), tiles = [];
    assert.equal(psd.width,1254);
    assert.equal(psd.height,1254);
    for(const [index,layer] of psd.children.entries()) {
        const {name,imageData:{width,height,data},left,top,clipping}=layer;
        if(name==='Mouth' || name==='Mouth-Round') continue;
        parts.set(name,{name,box:[left,top,width,height],data,
            clipTo:clipping ? psd.children[index-1].name : null});
    }
    const heights = new Uint16Array(atlas);
    const margin=9;
    for(const part of [...parts.values()].sort((a,b)=>b.box[3]-a.box[3])) {
        const [left,top,width,height]=part.box;
        const span=width+margin*2;
        let x=0, y=Infinity;
        for(let i=0;i+span<=atlas;i++) {
            let floor=0;
            for(let col=i;col<i+span;col++) floor=Math.max(floor,heights[col]);
            if(floor<y) { x=i; y=floor; }
        }
        assert.ok(y+height+2*margin<=atlas,'Atlas full at '+part.name);
        heights.fill(y+height+2*margin,x,x+span);
        part.tx=x+margin-left;
        part.ty=y+margin-top;
        tiles.push({input:Buffer.from(part.data),raw:{width,height,channels:4},
            left:x+margin,top:y+margin});
    }
    const texture = await sharp({create:{width:atlas,height:atlas,channels:4,background:'#00000000'}})
        .composite(tiles).png().toBuffer();
    return {parts,texture};
}

async function build() {
    const {parts,texture}=await pack();
    const scene=geometry(parts);
    assert.equal(parts.size,scene.meshes.length);
    const moc=compile({...scene,atlas});
    const info=rows=>rows.map(({id,name})=>({Id:id,Name:name,GroupId:''}));
    const display={Version:3,Parameters:info(scene.parameters),ParameterGroups:[],
        Parts:[],ArtMeshes:info(scene.meshes)};
    const physics=JSON.parse(readFileSync(join(leaders,'orsena/performance/LiviaStage.physics3.json')));
    ['Fringe','Hair tips','Pendant key'].forEach((name,i)=>{
        physics.Meta.PhysicsDictionary[i].Name=name;
        const group=physics.PhysicsSettings[i];
        group.Output[0].Scale=[2.5,2.1,2.9][i];
        group.Input[0].Weight=[62,55,43][i];
        group.Input[1].Weight=100-group.Input[0].Weight;
    });
    const files={Moc:'Attrea.moc3',Textures:['Attrea.png'],DisplayInfo:'Attrea.cdi3.json',
        Physics:'Attrea.physics3.json'};
    const base={Version:3,FileReferences:files,Groups:[
        {Target:'Parameter',Name:'EyeBlink',Ids:['ParamEyeLOpen','ParamEyeROpen']},
        {Target:'Parameter',Name:'LipSync',Ids:['ParamMouthOpenY']}
    ]};
    mkdirSync(runtime,{recursive:true});
    save(files.Textures[0],texture);
    save(files.Moc,moc);
    json(files.Physics,physics);
    json(files.DisplayInfo,display);
    json('Attrea.model3.json',base);
    const take=performanceFiles(join(runtime,'Attrea.model3.json'),true);
    for(const [file,data] of take.files) save(file,data);
    console.log(scene.meshes.length+' ArtMeshes, '+scene.warps.length+' warps, '+
        scene.parameters.length+' parameters, '+scene.meshes.reduce((n,m)=>n+m.triangles.length/3,0)+' triangles');
}
build().catch(error=>{console.error(error);process.exitCode=1;});
