# 使い方: python predict_museld.py chart.png rarvs_muse_dec.png museld_dec.png
# museld の公開ドキュメント・出力段の式（レベル 24.6..206.6、0.707、逆マトリクス、CRT 2.2、SMPTE C→sRGB）を
# 自前で書き直したモデルで、rarvs-muse の伝送値から museld の PNG 出力を予測し、実測と比べる。
import numpy as np
from PIL import Image
A,B,C=0.541579,-0.354155,-0.055193
inv_g=lambda x: A*np.maximum(x-B,0)**2.2+C
fwd_g=lambda y: np.maximum((y-C)/A,0)**(1/2.2)+B
def cgam(x):
    a=np.abs(x); y=np.where(a<=1/24,5/3*a,np.where(a<=1/8,-48/11*a*a+67/33*a-1/132,31/33*a+2/33)); return np.sign(x)*y
def cinv(y):
    a=np.abs(y); ya=5/72; yb=cgam(np.array(1/8))
    qa,qb=48/11,67/33
    x=np.where(a<=ya,0.6*a,np.where(a<=yb,(qb-np.sqrt(np.maximum(qb*qb-4*qa*(1/132+a),0)))/(2*qa),(a-2/33)*33/31)); return np.sign(y)*x
def srgb(l):
    l=np.clip(l,0,1); return np.where(l<=0.0031308,12.92*l,1.055*l**(1/2.4)-0.055)
def predict(s):  # s: R'G'B' 0..1
    L=inv_g(s); ym=0.294*L[...,0]+0.588*L[...,1]+0.118*L[...,2]
    cr=L[...,0]-ym; cb=0.8*(L[...,2]-ym)
    norm=np.sqrt(2)*223/112
    def code(c): return 112*cinv(cgam(np.clip(norm*c,-1,1)))   # 送信クリップ → museld の逆 C ガンマ
    R=code(cr)*0.707; Bm=code(cb)*0.707
    Y=16+223*ym
    lo,rng=24.6,206.6-24.6
    g=np.clip((Y-Bm/4-R/2-lo)/rng,0,1); b=np.clip((Y+1.25*Bm-lo)/rng,0,1); r=np.clip((Y+R-lo)/rng,0,1)
    lin=np.stack([np.clip(fwd_g(v),0,1)**2.2 for v in (r,g,b)],-1)
    M=np.array([[9.3892e-01,5.0196e-02,1.0270e-02],[1.7760e-02,9.6607e-01,1.6424e-02],[-1.6205e-03,-4.3710e-03,1.0053e+00]])
    return srgb(lin@M.T)*255
import sys
chart, ours_png, museld_png = sys.argv[1:4]
src=np.asarray(Image.open(chart).resize((1122,1032),Image.BILINEAR)).astype(float)/255
meas=np.asarray(Image.open(museld_png).convert('RGB')).astype(float)
ours=np.asarray(Image.open(ours_png).convert('RGB')).astype(float)
H,W=1032,1122
def patch(img,x,y,r=6): return img[y-r:y+r,x-r:x+r].reshape(-1,3).mean(0)
rows=[]
for i in range(11): rows.append(('gray%d'%i,int((i+0.5)*W/11),int(H*0.75)))
for i in range(8): rows.append(('bar%d'%i,int((i+0.5)*W/8),int(H*0.15)))
for i in range(6): rows.append(('hue%d'%i,int((i+0.5)*W/6),int(H*0.93)))
err=[]
print('%-6s %-18s %-18s %-18s %-18s'%('patch','source','rarvs-muse','museld','museld predicted'))
for n,x,y in rows:
    s=patch(src,x,y); p=predict(s[None,None,:])[0,0]; m=patch(meas,x,y)
    err.append(np.abs(p-m).max())
    f=lambda v: '(%5.1f %5.1f %5.1f)'%tuple(v)
    print('%-6s %s %s %s %s'%(n,f(s*255),f(patch(ours,x,y)),f(m),f(p)))
print('max |museld - predicted| = %.1f / 255, mean %.1f'%(max(err),np.mean(err)))
sys.exit(0 if max(err) < 4 else 1)
