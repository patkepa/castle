const assert=require('node:assert/strict');
const {test}=require('node:test');
const {join}=require('node:path');
const peek=require('../peek');
const refs=require('../runtime/Attrea.model3.json').FileReferences;
const read=file=>require(join(__dirname,'../runtime',file));
const parameters=new Set(read(refs.DisplayInfo).Parameters.map(p=>p.Id));
const driven=read(refs.Physics).PhysicsSettings.flatMap(group=>group.Output.map(o=>o.Destination.Id));

for (const edge of peek.edges) {
    test(edge+' motion matches the live entrance through every turn and hold',()=>{
        const name='Peek'+edge[0].toUpperCase()+edge.slice(1);
        const {Meta,Curves}=read(refs.Motions[name][0].File);
        assert.equal(Meta.Duration,peek.duration);
        assert.equal(Meta.Loop,true);
        assert.equal(Meta.Fps,60);
        assert.equal(Meta.CurveCount,Curves.length);
        const ids=Curves.map(c=>c.Id);
        assert.deepEqual(new Set(ids),parameters.difference(new Set(driven)));
        assert.equal(ids.length,new Set(ids).size);
        let count=0;
        for (const {Target,Id,Segments:s} of Curves) {
            assert.equal(Target,'Parameter');
            assert.ok(s.every(Number.isFinite));
            assert.equal(s[0],0);
            assert.equal(s.at(-2),peek.duration);
            assert.equal(s.at(-1),s[1]);
            for (let k=2;k<s.length;k+=3) {
                count++;
                assert.equal(s[k],0);
                const start=Math.round(s[k-2]*Meta.Fps), end=Math.round(s[k+1]*Meta.Fps);
                assert.ok(end>start && end<=peek.duration*Meta.Fps);
                if (!Id.startsWith('ParamPeek')) continue;
                for(let i=start;i<end;i++) {
                    const value=s[k-1]+(s[k+2]-s[k-1])*(i-start)/(end-start);
                    const live=peek.parameters(peek.sample(edge,i/Meta.Fps))[Id];
                    assert.ok(Math.abs(value-live)<.00006,Id+' frame '+i);
                }
            }
        }
        assert.equal(Meta.TotalSegmentCount,count);
        assert.equal(Meta.TotalPointCount,count+Curves.length);

        const sign=edge==='left'||edge==='sill' ? 1 : -1;
        const axis=edge==='left'||edge==='right' ? 'peekX' : 'peekY';
        for(const t of [0,peek.duration]) {
            assert.ok(sign*peek.sample(edge,t)[axis]>1);
            for(const i of [0,1]) assert.equal(peek.grip(edge,t,i),0);
        }
        const held=peek.sample(edge,peek.hold);
        assert.ok(sign*held[axis]>0 && sign*held[axis]<.4);
        for(const i of [0,1]) assert.equal(peek.grip(edge,peek.hold,i),1);
        if (edge==='ceiling') {
            assert.ok(Math.abs(held.angle-180)<12);
            assert.ok(Math.abs(held.angle+peek.gravity(held.angle).key)<30);
        }
    });
}
