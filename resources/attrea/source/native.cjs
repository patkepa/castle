// Render the local Live2D preview into transparent, offline GPUI assets.
// Usage: node resources/attrea/source/native.cjs /path/to/merwath
const {readFileSync,mkdirSync}=require('node:fs');
const {join,resolve}=require('node:path');
const root=resolve(__dirname,'../../..');
const leaders=resolve(process.argv[2] || join(root,'../merwath'),'assets/leaders');
const {chromium}=require(require.resolve('playwright',{paths:[leaders]}));
const sharp=require(require.resolve('sharp',{paths:[leaders]}));
const output=join(root,'crates/castle_app/assets/attrea');
require('./preview.cjs');
const preview=readFileSync(join(root,'target/portrait-exports/Attrea-browser/index.html'),'utf8');

// For edge visits keep the entire entrance and exit, shortening the long
// interactive holds. Names identify the Castle edge, not the gaze direction.
const takes=[
    ['right',192,0,7.55,84,'left'],
    ['left',192,0,7.55,84,'right'],
    ['ceiling',192,0,7.55,84,'ceiling'],
    ['sill',192,0,7.55,84,'sill'],
    ['caught',192,0,8,90],
    ['breach',256,0,7.8,94],
    ['knock',232,1,6.97,84],
    ['idle',232,0,3.98,80],
    ['wink',232,0,1.3,26],
    ['talk',96,0,3,60],
];
const delay=50;

async function render(browser,[name,size,start,end,count,edge]) {
    const page=await browser.newPage({viewport:{width:size,height:size},deviceScaleFactor:2});
    const act=edge?'peek':name;
    // The usual page clock and input handlers must never advance a pose
    // between our fixed time step and the compositor taking its snapshot.
    await page.setContent(preview.slice(0,preview.lastIndexOf('<script>')));
    await page.evaluate(act=>{
        document.body.dataset.scene='encounters';
        document.body.dataset.act=act;
        const actor=document.querySelector('#performer');
        document.body.replaceChildren(document.querySelector('.symbols'),actor);
        window.paint=createPortrait(document.querySelector('#stage'));
        window.paint(Motion.sample('idle',0),0,0);
    },act);
    await page.addStyleTag({content:`
        html,body { background:transparent!important }
        body::before,body::after { display:none!important }
        #performer { top:0!important;left:0!important;width:100vw!important;height:100vw!important;transform:none!important }
        [data-act=peek] #touch {mask:none}
    `});
    await page.waitForSelector('#stage[data-renderer="live2d"]');
    const height=name==='breach'?size/2:size;
    const clip={x:0,y:name==='breach'?size*.3125:0,width:size,height};
    const frames=[];
    for (let i=0;i<count;i++) {
        const t=start+(end-start)*i/(count-1);
        await page.evaluate(({name,edge,t,dt})=>{
            const touch=document.querySelector('#touch');
            const front=document.querySelector('#in-front');
            let pose;
            if (edge) {
                pose=Peek.sample(edge,t);
                // Raise the sill just enough to see both eyes at icon scale.
                if (edge==='sill') pose.peekY-=.115*(Motion.ease(t,.25,1.26)-Motion.ease(t,6.5,7.23));
                front.innerHTML=[365,888].map((at,i)=>{
                    const [x,y,a]={left:[1236,at,-90],right:[18,at,90],
                        ceiling:[at,18,180],sill:[at,1236,0]}[edge];
                    return `<use href="#grip" x="-87" y="-47" width="174" height="106"
                        transform="translate(${x} ${y}) rotate(${a}) scale(${i?-1:1} ${Peek.grip(edge,t,i)})"/>`;
                }).join('');
            } else if (Encounters.byId(name)) {
                const input={answered:true};
                pose=Encounters.sample(name,t,input);
                Effects.draw(name,pose,input,touch,document.querySelector('#behind'),front);
            } else if (name==='wink') {
                const at=s=>Motion.pose('idle',s+5,s,{tap:s});
                pose=Motion.follow(at(t),at(t-.11),at(t-.23),t);
            } else {
                pose=Motion.sample(name,t);
            }
            window.paint(pose,dt,name==='breach'?.76:.33);
            if (!document.querySelector('#stage[data-renderer="live2d"]')) throw Error('Lost Live2D surface');
        },{name,edge,t,dt:(end-start)/(count-1)});
        const png=await page.screenshot({clip,omitBackground:true});
        frames.push(await sharp(png).resize(size,height).ensureAlpha().raw().toBuffer());
    }
    await page.close();
    const raw={width:size,height:height*count,channels:4,pageHeight:height};
    const {size:bytes}=await sharp(Buffer.concat(frames),{raw})
        .webp({quality:83,effort:4,loop:1,delay:Array(count).fill(delay)})
        .toFile(join(output,name+'.webp'));
    console.log(name,bytes);
}

(async()=>{
    mkdirSync(output,{recursive:true});
    const browser=await chromium.launch({args:['--enable-unsafe-swiftshader']});
    try {
        for (const take of takes) await render(browser,take);
    } finally {
        await browser.close();
    }
})().catch(error=>{console.error(error);process.exitCode=1;});
