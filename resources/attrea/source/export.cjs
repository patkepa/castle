// Optional authoring step. Playback only needs index.html and local assets.
// Pass the path to the Merwath checkout as the first argument.
const {readFileSync}=require('node:fs');
const {join, resolve} = require('node:path');
const root = join(__dirname, '..');
const leaders = resolve(process.argv[2] || join(root,'../../../merwath'), 'assets/leaders');
const live = file => require(join(leaders, 'live', file));
const sharp = require(require.resolve('sharp', {paths:[leaders]}));
const {artwork,svg} = live('export.cjs');
const {check,restPose} = live('check.cjs');
const model = live('rig').create(require('../model'));
const faces = {
    idle:{}, smile:{smile:1,roll:-2}, pensive:{blink:1,sad:.35,pitch:.6},
    stern:{angry:1,pitch:.35}, talk:{open:1,round:.5,alert:.3}
};
async function build() {
    console.log(check(model));
    const psd = join(root,'attrea.psd');
    await artwork(model, psd, 1254, 1254);
    for (const [label,pose] of Object.entries(faces)) {
        const image = svg(model.portrait({...restPose(),...pose}), 480,480,'226 308 748 748');
        await sharp(image).resize(224).png().toFile(join(root,'art',label+'.png'));
    }
    const rest = svg(model.portrait(restPose()),1254,1254,model.sheetBox.join(' '));
    await sharp(rest).png().toFile(join(root,'art','attrea.png'));
    await sharp(rest).resize(96).png().toFile(join(root,'art','avatar.png'));

    // The sill runs across row 790. Only the fingertips extend below it.
    const peek = model.portrait({...restPose(),pitch:.26,roll:-3,gazeY:.28});
    const fingers = readFileSync(join(root,'grip.svg'),'utf8').replace(/<svg[^>]*>|<\/svg>/g,'');
    const cel = '<clipPath id="sill"><path d="M0 0H1254V790H0Z"/></clipPath>' +
        '<g clip-path="url(#sill)">'+peek+'</g>' +
        '<g transform="translate(263 752) scale(.865)">'+fingers+'</g>' +
        '<g transform="translate(991 752) scale(-.865 .865)">'+fingers+'</g>';
    await sharp(svg(cel,1254,846,'0 0 1254 846')).png().toFile(join(root,'art','peek.png'));

    // For side and ceiling overlays the model clips at its canvas edge.
    // Keep an extra 56 pixels on that side to paint the foreground fingers.
    const takes=require('../peek');
    for (const [edge,x,y,angle,crop] of [
        ['left',1254,627,-90,[416,0,894,1254]],
        ['right',0,627,90,[-56,0,894,1254]],
        ['ceiling',627,0,180,[0,-56,1254,1020]]
    ]) {
        const pose=takes.sample(edge,takes.hold);
        const art='<clipPath id="window"><rect width="1254" height="1254"/></clipPath>'+
            '<g clip-path="url(#window)"><g transform="'+takes.transform(pose)+'">'+model.portrait(pose)+'</g></g>'+
            `<g transform="translate(${x} ${y}) rotate(${angle})">`+
            '<g transform="translate(-364 -38) scale(.865)">'+fingers+'</g>'+
            '<g transform="translate(364 -38) scale(-.865 .865)">'+fingers+'</g></g>';
        await sharp(svg(art,crop[2],crop[3],crop.join(' '))).png().toFile(join(root,'art','peek-'+edge+'.png'));
    }
}
build().catch(error=>{console.error(error);process.exitCode=1;});
