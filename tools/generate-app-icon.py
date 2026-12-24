"""Deterministically rasterize the Agent Chat SVG and produce a multi-size ICO.

The intentionally tiny SVG subset (rect/linearGradient + absolute M/L/Q/Z paths)
keeps this native vector asset reproducible with Python and Pillow alone. No
browser, network, font, or image-generation dependency is needed at build time.
"""
from pathlib import Path
import re
import xml.etree.ElementTree as ET
from PIL import Image, ImageDraw, ImageColor

root = Path(__file__).resolve().parents[1]
svg = ET.parse(root/'assets/agent-chat.svg').getroot()
ns = '{http://www.w3.org/2000/svg}'
left, top, width, height = map(float, svg.attrib['viewBox'].split())
size = 1024
sx, sy = size/width, size/height
im = Image.new('RGBA', (size, size))
def xy(x,y):
    return ((x-left)*sx,(y-top)*sy)
def path_polygon(raw):
    tokens=re.findall(r'[MLQZ]|-?(?:\d+(?:\.\d*)?|\.\d+)',raw)
    if re.sub(r'[MLQZ]|-?(?:\d+(?:\.\d*)?|\.\d+)|[\s,]','',raw):
        raise ValueError('unsupported icon path')
    pos=0;points=[];current=(0.,0.)
    while pos<len(tokens):
        cmd=tokens[pos];pos+=1
        if cmd in ('M','L'):
            current=(float(tokens[pos]),float(tokens[pos+1]));pos+=2
            points.append(xy(*current))
        elif cmd=='Q':
            c=(float(tokens[pos]),float(tokens[pos+1]));dest=(float(tokens[pos+2]),float(tokens[pos+3]));pos+=4
            for i in range(1,33):
                t=i/32;u=1-t
                points.append(xy(u*u*current[0]+2*u*t*c[0]+t*t*dest[0],u*u*current[1]+2*u*t*c[1]+t*t*dest[1]))
            current=dest
        elif cmd=='Z':
            if pos!=len(tokens):raise ValueError('multiple SVG subpaths unsupported')
        else: raise ValueError(f'Unsupported command {cmd}')
    return points

for child in svg:
    if child.tag==ns+'defs':continue
    if child.tag==ns+'rect':
        x,y,w,h,rx=(float(child.attrib[k]) for k in ('x','y','width','height','rx'))
        mask=Image.new('L',im.size);ImageDraw.Draw(mask).rounded_rectangle((*xy(x,y),*xy(x+w,y+h)),radius=rx*sx,fill=255)
        id_=child.attrib['fill'].removeprefix('url(#').removesuffix(')')
        gradient=next(g for g in svg.findall(f'.//{ns}linearGradient') if g.attrib['id']==id_)
        x1,y1,x2,y2=(float(gradient.attrib[k]) for k in ('x1','y1','x2','y2'))
        stops=[(float(s.attrib['offset']),ImageColor.getrgb(s.attrib['stop-color'])) for s in gradient]
        if [t for t,_ in stops]!=[0.,1.]:raise ValueError('Expected two gradient stops')
        a,b=stops[0][1],stops[1][1];dx=x2-x1;dy=y2-y1;denom=dx*dx+dy*dy
        # SVG objectBoundingBox gradient coordinates. Integer output is exact
        # apart from the advertised supersampled edge antialias at export.
        layer=Image.new('RGBA',im.size);pix=layer.load();mx0,my0=xy(x,y);mw=w*sx;mh=h*sy
        for py in range(size):
            fy=(py+0.5-my0)/mh
            for px in range(size):
                fx=(px+0.5-mx0)/mw
                t=max(0.,min(1.,((fx-x1)*dx+(fy-y1)*dy)/denom))
                pix[px,py]=(*(round(aa+(bb-aa)*t) for aa,bb in zip(a,b)),255)
        layer.putalpha(mask);im.alpha_composite(layer)
    elif child.tag==ns+'path':
        ImageDraw.Draw(im).polygon(path_polygon(child.attrib['d']),fill=child.attrib['fill'])
    else: raise ValueError(f'Unsupported SVG element {child.tag}')
icon=im.resize((256,256),Image.Resampling.LANCZOS)
(root/'target').mkdir(exist_ok=True)
icon.save(root/'target/agent-chat-icon-base.png')
# Windows Rune loads bitmap images at several concrete sizes, including 16/32.
icon.save(root/'assets/agent-chat.ico',format='ICO',bitmap_format='bmp',
          sizes=[(i,i) for i in [16,20,24,32,40,48,64,96,128,256]])
