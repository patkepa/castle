# Cuts the mockup's fonts: fixed width and weight, with letter and word spacing baked in,
# because Castle's UI framework can't adjust spacing. Needs fonttools, brotli and skia-pathops.
# Run: python3 cut.py HubotSans.ttf MartianMono.ttf [output folder]   (the variable fonts from Google Fonts)
import os,sys
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools import subset
H,M=sys.argv[1:3];out=(sys.argv[3] if len(sys.argv)>3 else os.path.dirname(os.path.abspath(__file__)))+'/'
U=list(range(0x20,0x7f))+list(range(0xa0,0x180))+[0x2013,0x2014,0x2018,0x2019,0x201c,0x201d,0x2026,0x2190,0x2191,0x2192,0x2193,0x2212,0x00d7]
def cut(src,name,axes,track=0,word=0,open0=False,feats=('kern','liga','tnum','case','ccmp','locl','mark')):
    f=instantiateVariableFont(TTFont(src),axes)
    if open0: plain_zero(f)
    upm=f['head'].unitsPerEm;h=f['hmtx'];sp=f.getBestCmap()[32]
    for g,(a,l) in list(h.metrics.items()):
        if a: h.metrics[g]=(a+round(track*upm)+(round(word*upm) if g==sp else 0),l)
    o=subset.Options();o.layout_features=list(feats);o.flavor='woff2';o.name_IDs=[0,13,14];o.notdef_outline=True;o.drop_tables+=['STAT','DSIG']
    s=subset.Subsetter(o);s.populate(unicodes=U);s.subset(f);f.flavor='woff2';f.save(out+name+'.woff2');print(name,os.path.getsize(out+name+'.woff2')//1024,'KB')
def plain_zero(f):
    # the typeface draws a bar through its zero, which reads as an 8 at small sizes; open it up
    import pathops
    from fontTools.pens.ttGlyphPen import TTGlyphPen
    gs=f.getGlyphSet();glyf=f['glyf'];done=[]
    for n in ('zero','zero.tf','zero.tnum'):
        if n not in glyf.keys(): continue
        p=pathops.Path();gs[n].draw(p.getPen(glyphSet=gs));cs=sorted(p.contours,key=lambda c:-abs(c.area))
        if len(cs)<3: continue
        outer,holes=cs[0],sorted(cs[1:3],key=lambda c:c.bounds[1])
        lo,hi=holes;y0,y1=lo.bounds[3],hi.bounds[1]
        def edge(c,y):
            xs=[q[0] for _,pts in c.segments for q in pts if abs(q[1]-y)<14];return min(xs),max(xs)
        a,b=edge(lo,y0),edge(hi,y1);bridge=pathops.Path();pen=bridge.getPen()
        pen.moveTo((a[0],y0-2));pen.lineTo((a[1],y0-2));pen.lineTo((b[1],y1+2));pen.lineTo((b[0],y1+2));pen.closePath()
        def solo(c):
            q=pathops.Path()
            for v,pts in c.segments: getattr(q.getPen(),v)(*pts)
            return q
        hole=pathops.op(pathops.op(solo(lo),solo(hi),pathops.PathOp.UNION),bridge,pathops.PathOp.UNION)
        z=pathops.op(solo(outer),hole,pathops.PathOp.DIFFERENCE);pen=TTGlyphPen(None);z.draw(pen);glyf[n]=pen.glyph()
        f['hmtx'][n]=(f['hmtx'][n][0],getattr(glyf[n],'xMin',0));done.append((n,len(cs)))
    print('  zero:',done)
for w in (400,500,600): cut(H,f'text-{w}',dict(wdth=100,wght=w),.01,.04,True)
cut(H,'head-600',dict(wdth=106,wght=600),0,.03,True)
cut(H,'show-700',dict(wdth=112,wght=680),-.004,.02,True)
# letters caught mid-change
for n,wd,wt in (('v1',75,900),('v2',125,250),('v3',125,900),('v4',75,300)): cut(H,n,dict(wdth=wd,wght=wt),0,0,False,())
cut(M,'code-400',dict(wdth=78,wght=380),0,0,False,('ccmp','locl','mark'))
