// Build an offline preview for this machine. Leave the SDK in ignored local
// output, outside Castle's authored files and the distributable model.
const {readFileSync,writeFileSync,mkdirSync}=require('node:fs');
const {join,resolve}=require('node:path');
const root=join(__dirname,'..');
const output=resolve(root,'../../target/portrait-exports/Attrea-browser');
const merwath=resolve(process.argv[2] || join(root,'../../../merwath'));
const live=join(merwath,'assets/leaders/live');
const read=file=>readFileSync(join(root,file),'utf8');
const bytes=file=>readFileSync(join(root,file)).toString('base64');
const {FileReferences:refs}=JSON.parse(read('runtime/Attrea.model3.json'));
const actor={moc:bytes('runtime/'+refs.Moc),atlas:bytes('runtime/'+refs.Textures[0]),
    physics:bytes('runtime/'+refs.Physics)};
const sdk=readFileSync(join(merwath,'apps/client/cubism/sdk.js'),'utf8');
const host=readFileSync(join(live,'cubism-stage.js'),'utf8')
    .replace(/\binner(Width|Height)\b/g,'canvas.client$1')
    .replace('shortEdge <= 320','shortEdge <= 540');
const thumbs={};
for(const name of ['idle','smile','pensive','stern','talk']) {
    thumbs[name]='data:image/png;base64,'+bytes('art/'+name+'.png');
}
const scripts=[read('live/motion.js'),sdk,readFileSync(join(live,'cubism.js'),'utf8'),host,
    'window.AttreaData='+JSON.stringify(actor)+';window.AttreaThumbs='+JSON.stringify(thumbs)+';',
    read('peek.js'),read('hands.js'),read('model.js'),read('player.js'),
    read('encounters.js'),read('effects.js'),read('theater.js'),read('stage.js')];
const tag=code=>'<script>'+code.replace(/<\/script/gi,'<\\/script')+'\n</script>';
const css=read('stage.css').replace('keep.png','data:image/png;base64,'+bytes('keep.png'));
const html=read('index.html')
    .replace('<link rel="stylesheet" href="stage.css">',()=>'<style>'+css+'</style>')
    .replace(/(castle|grip)\.svg/g,file=>'data:image/svg+xml;base64,'+bytes(file))
    .replace(/    <script src="live\/motion\.js">[\s\S]*?<\/body>/,()=>scripts.map(tag).join('\n')+'\n</body>');
mkdirSync(output,{recursive:true});
writeFileSync(join(output,'index.html'),html);
console.log(join(output,'index.html'));
