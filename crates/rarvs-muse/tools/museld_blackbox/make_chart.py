# MUSE 黒箱テスト用のテストチャート（1920x1035）を作る。使い方: python make_chart.py chart.png
import sys, numpy as np
from PIL import Image
W,H=1920,1035
y,x=np.mgrid[0:H,0:W].astype(np.float32)
img=np.zeros((H,W,3),np.float32)
# 上段: 75% カラーバー
bars=[(1,1,1),(1,1,0),(0,1,1),(0,1,0),(1,0,1),(1,0,0),(0,0,1),(0,0,0)]
top=H//3
for i,c in enumerate(bars):
    img[:top, i*W//8:(i+1)*W//8]=np.array(c)*0.75
# 中段左: 水平ゾーンプレート（周波数が右へ上がる）、中段右: 同心円ゾーンプレート
mid=slice(top,2*top)
xs=x[mid,:W//2]; img[mid,:W//2]=(0.5+0.4*np.sin(np.pi*xs**2/(W/2)*0.9))[...,None]
xr=x[mid,W//2:]-W*0.75; yr=y[mid,W//2:]-1.5*top
img[mid,W//2:]=(0.5+0.4*np.cos(np.pi*(xr**2+yr**2)/600))[...,None]
# 下段: 灰色の階段と色相の傾斜
bot=slice(2*top,H)
xb=x[bot]
steps=np.floor(xb/(W/11))/10
hue=xb/W*6
r=np.clip(np.abs(hue-3)-1,0,1); g=np.clip(2-np.abs(hue-2),0,1); b=np.clip(2-np.abs(hue-4),0,1)
half=(y[bot]-2*top)<(H-2*top)/2
img[bot]=np.where(half[...,None],steps[...,None],np.stack([r,g,b],-1)*0.8+0.1)
Image.fromarray((np.clip(img,0,1)*255+0.5).astype(np.uint8)).save(sys.argv[1])
