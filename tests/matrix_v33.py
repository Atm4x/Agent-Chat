"""Reproduction of the supplied 6x6 selector illustration using existing SDK primitives.
Illustrative layout only; no mathematical verification is implied.
"""
from report_v15 import box,txt,label,shape,block

def matrix():
    shapes=[]; labels=[]
    tile=48; step=57; left=95; top=90; active='#0b827e'; dark='#191c20'; edge='#34383c'
    def cell(id,x,y,selected,header=False):
        shapes.append(shape(id,{'kind':'rounded_rect','at':[x,y],'size':[tile,tile],'radius':8 if header else 6},fill=active if selected else dark,stroke=active if selected else ('#202326' if header else edge),stroke_width=1.5))
        if header: labels.append(label('1' if selected else '0',[x,y+5],[tile,tile-10],font_size=22,align='center',color='#e7e9ed'))
    for c in range(6): cell(f'col{c}',left+c*step,16,c==3,True)
    for r in range(6):
        cell(f'row{r}',15,top+r*step,r==2,True)
        for c in range(6):cell(f'cell{r}_{c}',left+c*step,top+r*step,r==2 and c==3)
    scene={'type':'graphics','spec':{'width':445,'height':430,'transparent':True,'centered':True,'shapes':shapes,'labels':labels}}
    return box([scene,txt('36 термов, 10 свободных битов',size=22,align='center'),txt('One-hot используется только для конструктивного восстановления свидетеля. Сам алгоритм не требует дополнительных one-hot ограничений.',size=13,color='muted')],padding=14,radius=12,background='background',border={'color':'edge'},gap=16)

def message():
    return '### Новый механизм\n\nВместо линейного списка селекторов используем две группы с нечётной чётностью. Каждая пара активных селекторов соответствует одному допустимому терму проекции.\n\n'+block(matrix())

if __name__=='__main__':
    import sys,time
    from http_acceptance import Client
    a=Client();a.connect('selector-matrix-v33','Matrix example');m=message();r=a.tool('validate_message',text=m);assert r['structuredContent']['valid'],r
    print('PASS: existing native DSL validated 48 rounded rects, 12 labels and report layout',flush=True)
    if 'gui' in sys.argv:
        from live_v9 import tool,wait_window,D,snap
        from Xlib import X
        w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync()
        tool(a,'send_message',text=m,request_id='matrix-example');time.sleep(1.0);snap('matrix.png')
