"""Native reactive selector matrix, an illustrative UI fixture, not a proof.
The model-facing JSON describes three shape families and two label families.
"""
import json, os, sys, time
from http_acceptance import Client
from report_v15 import box, txt, block
from matrix_v33 import matrix as static_matrix

def var(name): return {'var': name}
def op(name, *args): return {'op': name, 'args': list(args)}
def fixture():
    idx=var('shape_index'); r=op('floor',op('div',idx,6)); c=op('sub',idx,op('mul',6,r))
    x=lambda n:op('add',95,op('mul',57,n))
    y=lambda n:op('add',90,op('mul',57,n))
    active='#0b827e'; dark='#191c20'; edge='#34383c'
    sel=lambda n,k:op('eq',n,var(k))
    def shape(id,n,at,selected,updates,header=False):
        return {'id':id,'repeat':{'count':n,'limit':n},'geometry':{'kind':'rounded_rect','at':at,'size':[48,48],'radius':8 if header else 6},'fill':op('if',selected,active,dark),'stroke':op('if',selected,active,'#202326' if header else edge),'stroke_width':1.5,'on_click':updates}
    def label(at,k):
        return {'repeat':{'count':6,'limit':6},'at':at,'size':[48,38],'value':op('if',sel(idx,k),1,0),'font_size':22,'align':'center','color':'#e7e9ed'}
    scene={'type':'graphics','spec':{'width':445,'height':430,'transparent':True,'centered':True,'shapes':[
        shape('cell',36,[x(c),y(r)],op('and',sel(r,'row'),sel(c,'col')),{'row':r,'col':c}),
        shape('col',6,[x(idx),16],sel(idx,'col'),{'col':idx},True),
        shape('row',6,[15,y(idx)],sel(idx,'row'),{'row':idx},True)],
        'labels':[label([x(idx),21],'col'),label([15,op('add',5,y(idx))],'row')]}}
    return {'type':'document','state':{'row':2,'col':3},'children':[box([scene,txt('36 термов, 10 свободных битов',size=22,align='center'),txt('Строка {{row}}, столбец {{col}} (индексы с нуля). Нажмите на селектор или клетку.',size=13,color='muted',align='center')],padding=14,radius=12,background='background',border={'color':'edge'},gap=12)]}

def check(a):
    new=fixture();old=static_matrix()
    measure=lambda d:len(json.dumps(d,ensure_ascii=False,separators=(',',':')).encode())
    for node in [old,new]:
        result=a.tool('validate_message',text=block(node))['structuredContent'];assert result['valid'],result
    print(f'PASS old static {measure(old)} bytes (48 shapes,12 labels); reactive {measure(new)} bytes (3 shape,2 label templates)',flush=True)
    return new

if __name__=='__main__':
    a=Client();a.connect('selector-v38','Reactive matrix');new=check(a)
    if 'gui' in sys.argv:
        from live_v9 import D,wait_window,snap,tool
        from Xlib import X
        from visual_v9 import click,state
        w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync()
        tool(a,'send_message',text='### Интерактивные селекторы\n\n'+block(new),request_id='matrix-v38');time.sleep(1.3)
        before=snap('matrix-before.png')
        def center(image):
            # Find active tile components by exact interior color (not antialias edges).
            pix=image.load(); pts={(x,y) for y in range(image.height) for x in range(image.width) if pix[x,y]==(11,130,126)}
            groups=[]
            while pts:
                p=pts.pop();stack=[p];group=[p]
                while stack:
                    x,y=stack.pop()
                    for q in [(x-1,y),(x+1,y),(x,y-1),(x,y+1)]:
                        if q in pts:pts.remove(q);stack.append(q);group.append(q)
                if len(group)>100:groups.append(group)
            coords=sorted([(round(sum(x for x,y in g)/len(g)),round(sum(y for x,y in g)/len(g))) for g in groups],key=lambda p:p[1])
            assert len(coords)==3,coords
            top=coords[0];left,cell=sorted(coords[1:]);return top,left,cell
        top,left,cell=center(before)
        dx=(cell[1]-top[1])*57/188
        # First choose a different column, then a different row, then a grid cell.
        click(round(top[0]-2*dx),top[1]);time.sleep(.4);after=snap('matrix-column.png');assert state()['col']==1,state();assert center(after)[0][0]<top[0]
        click(left[0],round(left[1]+2*dx));time.sleep(.4);after=snap('matrix-row.png');assert state()['row']==4,state()
        # Pixel coordinates of row0,col0 from original col3 and row2.
        click(round(top[0]-3*dx),round(left[1]-2*dx));time.sleep(.4);after=snap('matrix-final.png');assert state()['row']==0 and state()['col']==0,state()
        assert len(center(after))==3
        assert tool(a,'pull_messages',after_id=0)['message'] is None
        print('PASS native repeated hit targets, reactive fills, persisted row and column, no outbound message',flush=True)
