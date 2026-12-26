import sys
# plate with n square through-holes on a 2 mm grid; vertices and edges shared
def step(n,path,nx,zig=False):
    L=[];ids=[0]
    def e(s): ids[0]+=1; L.append(f"#{ids[0]}={s};"); return ids[0]
    P={};V={};D={};E={}
    def pt(p):
        if p not in P: P[p]=e("CARTESIAN_POINT('',(%r,%r,%r))"%tuple(map(float,p)))
        return P[p]
    def vx(p):
        if p not in V: V[p]=e(f"VERTEX_POINT('',#{pt(p)})")
        return V[p]
    def dr(d):
        if d not in D: D[d]=e("DIRECTION('',(%r,%r,%r))"%tuple(map(float,d)))
        return D[d]
    def edge(a,b):
        k=(min(a,b),max(a,b))
        if k not in E:
            a0,b0=k; l=sum((x-y)**2 for x,y in zip(a0,b0))**.5
            d=tuple((y-x)/l for x,y in zip(a0,b0)); v=e(f"VECTOR('',#{dr(d)},1.)"); c=e(f"LINE('',#{pt(a0)},#{v})")
            E[k]=e(f"EDGE_CURVE('',#{vx(a0)},#{vx(b0)},#{c},.T.)")
        return e(f"ORIENTED_EDGE('',*,*,#{E[k]},{'.T.' if a==k[0] else '.F.'})")
    def loop(ps): return e("EDGE_LOOP('',(%s))"%",".join("#%d"%edge(ps[i],ps[(i+1)%len(ps)]) for i in range(len(ps))))
    def face(loops,o,z,x):
        bs=[e(("FACE_OUTER_BOUND" if i==0 else "FACE_BOUND")+f"('',#{loop(l)},.T.)") for i,l in enumerate(loops)]
        ax=e(f"AXIS2_PLACEMENT_3D('',#{pt(o)},#{dr(z)},#{dr(x)})"); pl=e(f"PLANE('',#{ax})")
        return e("ADVANCED_FACE('',(%s),#%d,.T.)"%(",".join("#%d"%b for b in bs),pl))
    ny=(n+nx-1)//nx; W,H,T=2*nx+2,2*ny+2,2
    R=[(0,0,W,H)]+[(1.5+2*(i%nx),1.5+2*(i//nx),2.5+2*(i%nx),2.5+2*(i//nx)) for i in range(n)]
    c=lambda r,z:[(r[0],r[1],z),(r[2],r[1],z),(r[2],r[3],z),(r[0],r[3],z)]
    if zig: R=[]
    F=[] if zig else [face([c(R[0],T)]+[c(r,T)[::-1] for r in R[1:]],(0,0,T),(0,0,1),(1,0,0)),face([c(R[0],0)[::-1]]+[c(r,0) for r in R[1:]],(0,0,0),(0,0,-1),(1,0,0))]
    N=[(0,-1,0),(1,0,0),(0,1,0),(-1,0,0)]
    for k,r in enumerate(R):
        b,t=c(r,0),c(r,T)
        for i in range(4):
            j=(i+1)%4; q=[b[i],b[j],t[j],t[i]]; m=N[i]
            if k: q=q[::-1]; m=tuple(-v for v in m)
            F.append(face([q],b[i],m,(0,0,1)))
    if zig:
        F=[]; m=n; top=[(2*i,10+(i%2)*2) for i in range(m)]
        poly=[(0,0),(2*(m-1),0)]+top[::-1]
        at=lambda z:[(x,y,z) for x,y in poly]
        b,t=at(0),at(T); k=len(poly)
        F.append(face([t],(0,0,T),(0,0,1),(1,0,0))); F.append(face([b[::-1]],(0,0,0),(0,0,-1),(1,0,0)))
        for i in range(k):
            j=(i+1)%k; dx,dy=b[j][0]-b[i][0],b[j][1]-b[i][1]; l=(dx*dx+dy*dy)**.5
            F.append(face([[b[i],b[j],t[j],t[i]]],b[i],(dy/l,-dx/l,0),(0,0,1)))
    sh=e("CLOSED_SHELL('',(%s))"%",".join("#%d"%f for f in F)); s=e(f"MANIFOLD_SOLID_BREP('plate',#{sh})")
    u=e("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");a=e("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");g=e("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())")
    t=e(f"UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#{u},'distance_accuracy_value','')")
    cx=e(f"(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{t}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{u},#{a},#{g}))REPRESENTATION_CONTEXT('',''))")
    ax=e(f"AXIS2_PLACEMENT_3D('',#{pt((0,0,0))},#{dr((0,0,1))},#{dr((1,0,0))})")
    rp=e(f"ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{ax},#{s}),#{cx})")
    ac=e("APPLICATION_CONTEXT('automotive design')");e(f"APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{ac})")
    pc=e(f"PRODUCT_CONTEXT('',#{ac},'mechanical')");pr=e(f"PRODUCT('plate','plate','',(#{pc}))");pf=e(f"PRODUCT_DEFINITION_FORMATION('','',#{pr})")
    dc=e(f"PRODUCT_DEFINITION_CONTEXT('part definition',#{ac},'design')");pd=e(f"PRODUCT_DEFINITION('design','',#{pf},#{dc})");ps=e(f"PRODUCT_DEFINITION_SHAPE('','',#{pd})");e(f"SHAPE_DEFINITION_REPRESENTATION(#{ps},#{rp})")
    open(path,"w").write("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('p','2026-01-01T00:00:00',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n"+"\n".join(L)+"\nENDSEC;\nEND-ISO-10303-21;\n")
    print(path,"volume",(W*H-n)*T,"faces",4*n+6)
if __name__=="__main__": step(int(sys.argv[1]),sys.argv[2],int(sys.argv[3]),len(sys.argv)>4)
