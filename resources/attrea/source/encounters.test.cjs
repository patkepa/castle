const assert=require('node:assert/strict');
const {test}=require('node:test');
const {takes,sample}=require('../encounters');
const hands=require('../hands');
const peek=require('../peek');
const {parameters}=require('./rig.cjs');
const files=require('../runtime/Attrea.model3.json').FileReferences;
const physics=require('../runtime/'+files.Physics).PhysicsSettings;
const driven=new Set(physics.flatMap(group=>group.Output.map(o=>o.Destination.Id)));
const controls=new Map(parameters.filter(p=>!driven.has(p.id)).map(p=>[p.id,p.keys]));

for (const {id,title,duration,hold} of takes) {
    test(title+' exports one complete, bounded take and leaves physics to the host',()=>{
        const group=id[0].toUpperCase()+id.slice(1);
        const {Meta,Curves}=require('../runtime/'+files.Motions[group][0].File);
        assert.equal(Meta.Duration,duration);
        assert.equal(Meta.Fps,60);
        assert.equal(Meta.Loop,false);
        assert.equal(Curves.length,Meta.CurveCount);
        assert.equal(Curves.length,controls.size);
        assert.deepEqual(new Set(Curves.map(c=>c.Id)),new Set(controls.keys()));
        const frames=Array.from({length:duration*60+1},(_,i)=>{
            const pose=sample(id,i/60);
            return {...hands.parameters(pose),...peek.parameters(pose)};
        });
        let segments=0;
        for (const {Target,Id,Segments:s} of Curves) {
            assert.equal(Target,'Parameter');
            const keys=controls.get(Id);
            for (let k=1;k<s.length;k+=3) {
                assert.ok(s[k]>=keys[0] && s[k]<=keys.at(-1),Id+' at '+s[k-1]);
                if (k===1) continue;
                segments++;
                assert.equal(s[k-2],0);
                const a=Math.round(s[k-4]*60), b=Math.round(s[k-1]*60);
                assert.ok(b>a && b<frames.length);
                if (!(Id in frames[a])) continue;
                for(let j=a;j<=b;j++) {
                    const value=s[k-3]+(s[k]-s[k-3])*(j-a)/(b-a);
                    assert.ok(Math.abs(value-frames[j][Id])<.00006,Id+' frame '+j);
                }
            }
            assert.equal(s[0],0);
            assert.equal(s.at(-2),duration);
        }
        assert.equal(segments,Meta.TotalSegmentCount);
        assert.equal(segments+Curves.length,Meta.TotalPointCount);
        assert.ok(hold>0 && hold<duration);
        assert.equal(frames.at(-1).ParamKeyOff,0);
        assert.equal(frames.at(-1).ParamHand,0);
    });
}

test('the hands find the slit before it opens and release when it closes',()=>{
    const at=t=>sample('breach',t);
    assert.ok(at(.93).grips.every(g=>g>.7));
    assert.equal(at(.93).openSlit,0);
    assert.ok(at(3).openSlit>.99);
    assert.equal(at(8).seam,0);
    assert.deepEqual(at(8).grips,[0,0]);
});

test('the same two contacts lead to a wink on reply and a shrug on silence',()=>{
    for (const t of sample('knock',0).taps) {
        const impact=sample('knock',t);
        assert.equal(impact.grip,0);
        assert.ok(impact.handSize>1.5);
        assert.equal(impact.hand,1);
    }
    const waiting=sample('knock',6.5);
    const answered=sample('knock',6.5,{answered:true});
    assert.equal(answered.wink,1);
    assert.ok(answered.smile>waiting.smile && answered.blink<waiting.blink);
});

test('key detaches into closed fingers and only opens the door after turning',()=>{
    const at=t=>sample('key',t);
    assert.equal(at(1.43).keyOff,0);
    assert.equal(at(1.7).keyOff,1);
    assert.equal(at(1.7).grip,1);
    assert.equal(at(3.2).keyTurn,-90);
    assert.equal(at(3.2).door,0);
    assert.equal(at(5.1).door,1);
    assert.equal(at(5.1).hand,0);
    assert.equal(at(5.1).keyOff,1);
    assert.equal(at(9.3).escape,1);
    assert.equal(at(11).door,0);
});

test('the two actors look toward each other and only the echo dissolves',()=>{
    const a=sample('duplicate',3), b=sample('duplicate',3,{},true);
    assert.ok(a.peekX>0 && a.gazeX<0 && b.peekX<0 && b.gazeX>0);
    assert.equal(sample('duplicate',5.3,{},true).dissolve,1);
    assert.equal(sample('duplicate',5.3).dissolve,0);
});

test('the face retreats, falls and wakes at their respective cues',()=>{
    assert.ok(sample('caught',4).peekX>1 && sample('caught',6.6).peekX<.53);
    assert.ok(sample('gravity',3.7).peekY>1 && sample('gravity',5.6).peekY<0);
    assert.equal(sample('sleep',5).blink,1);
    assert.equal(sample('sleep',7.4).alert,1);
    assert.equal(sample('thief',3).grip,1);
    assert.equal(sample('thief',4.7).grip,2);
});
