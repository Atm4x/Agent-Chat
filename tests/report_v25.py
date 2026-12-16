"""Recreate the visible structures from four user-supplied screenshots using native DSL.
The graph/values are illustrative layout fixtures, not a proof or independent result.
"""
import sys,time,uuid
from http_acceptance import Client
from review_v20 import ok
from report_v15 import box,txt,label,shape,frame,block


def scene(width,height,shapes,labels=()):
    return {'type':'graphics','spec':{'width':width,'height':height,'transparent':True,'centered':True,'shapes':shapes,'labels':list(labels)}}
def math(tex):return {'type':'math','tex':tex}
def icon(name,**style):return {'type':'icon','spec':dict(name=name,**style)}
def line(name,points,color='#78899b',width=1.6):return shape(name,{'kind':'polyline','points':points},stroke=color,stroke_width=width)
def circle(name,p,r=7,color='#6d829a'):return shape(name,{'kind':'circle','center':p,'radius':r},fill=color)
def rounded(name,at,size,fill,stroke):return shape(name,{'kind':'rounded_rect','at':at,'size':size,'radius':6},fill=fill,stroke=stroke,stroke_width=1.4)

def segments():
    s=[];ls=[];green='#29ad69';grey='#8795a7'
    for i in range(8):
        x=14+66*i;active=i in (0,1,3,4,7)
        s.append(rounded('slot'+str(i),[x,9],[54,54],'#0b2117' if active else '#14191f',green if active else grey))
        ls.append(label(str(i+1),[x,18],[54,36],font_size=19))
    for k,(a,b) in enumerate([(0,1),(3,4),(7,7)]):
        x=14+66*a;end=14+66*b+54
        s.append(line('brace'+str(k),[[x,76],[x,85],[end,85],[end,76]],green,2))
        ls.append(label(f'Сегмент {k+1}',[max(0,(x+end)/2-47),93],[94,20],font_size=13))
    return frame([txt('Состояние частично вычисленного множителя',tone='muted',size=15),scene(560,120,s,ls),txt('Храним произведения сегментов и незавершённые наблюдения',size=13,align='center'),{'type':'divider'},box([box([math(r'2^{\rho_i(t)}'),txt('Линейные наблюдения',tone='muted',align='center')],flex=1),box([math(r'w_i^{2c_i(t)}'),txt('Матричные состояния',tone='muted',align='center')],flex=1)],direction='row',gap=10)])

def cube_compare():
    p=[(30,26),(145,26),(30,141),(145,141),(105,94),(220,94),(105,209),(220,209)]
    es=[(0,1),(0,2),(1,3),(2,3),(4,5),(4,6),(5,7),(6,7),(0,4),(1,5),(2,6),(3,7)]
    cube=scene(250,234,[line('e'+str(i),[list(p[a]),list(p[b])]) for i,(a,b) in enumerate(es)]+[circle('v'+str(i),list(v),9) for i,v in enumerate(p)])
    squares=[]
    for i,(x,y) in enumerate([(25,20),(150,20),(25,132),(150,132)]):
        ps=[[x,y],[x+78,y],[x+78,y+78],[x,y+78]]
        squares.append(line(f'square{i}',ps+[ps[0]],'#29ad69',2))
        squares.extend(circle(f'square{i}v{j}',p,7,'#29ad69') for j,p in enumerate(ps))
    cycles=scene(250,234,squares)
    return frame([box([box([txt('Общая структура',weight=650,size=16),cube,txt('Большой глобальный интерфейс',tone='muted')],flex=1,gap=9),box([txt('Попарная свёртка',weight=650,size=16),cycles,txt('Независимые циклы размера 4',tone='muted')],flex=1,gap=9)],direction='row',gap=16)])

def locked():
    cards=[box([txt(x,size=19,weight=650,align='center'),icon('lock',size=21,color='muted',label='Заблокирован'),txt('Заблокирован',tone='muted',align='center',size=13)],flex=1,align='center',gap=10,padding=13,radius=9,border={'color':'edge'}) for x in ('u','v','w')]
    s=[];ls=[];xs=[65,280,495];bottom=[65,230,495];colors='#818d99'
    for i,j in [(0,0),(2,0),(0,1),(1,1),(1,2),(2,2)]:s.append(line(f'edge{i}{j}',[[xs[i],47],[bottom[j],114]],colors,1.3))
    for i,x in enumerate(xs):
        s.append(shape('upper'+str(i),{'kind':'circle','center':[x,29],'radius':23},fill='#12171d',stroke='#78899b',stroke_width=1.4));ls.append(label('abc'[i],[x-23,12],[46,34],font_size=18))
    for i,x in enumerate(bottom):
        s.append(rounded('product'+str(i),[x-38,114],[76,43],'#10251a','#29ad69'));s.append(line('output'+str(i),[[x,157],[x,185]],'#29ad69',1.6));ls.append(label(['ac','ab','bc'][i],[x-38,121],[76,28],font_size=18));ls.append(label(['v','u','w'][i],[x-30,189],[60,26],font_size=18))
    return frame([txt('Последовательное исключение',tone='muted',size=15),box(cards,direction='row',gap=10),txt('Все семь ненулевых направлений внутреннего пространства проверены. Допустимых одноразрядных сокращений нет.',tone='muted'),{'type':'divider'},txt('Совместное нелинейное исключение',tone='muted',size=15),scene(560,220,s,ls),txt('Все три внутренние координаты исключены',tone='success',size=16,weight=650)])

FORMULAS=r'''\begin{aligned}
a(u+b)&=0,\\
a(v+c)&=0,\\
(b+c)(u+v+a)&=0,\\
b(w+c)&=0,\\
b(u+w+a+c)&=0,\\
c(v+w+a+b)&=0,\\
(a+c)(u+v+w+b)&=0.
\end{aligned}'''

def formula_report():return box([math(FORMULAS),txt('Все вычисления над полем с двумя элементами.',tone='muted'),math(r'\boxed{u=ab,\qquad v=ac,\qquad w=bc.}')],gap=12)

def main():
    a=Client();a.connect('scientific-v25-'+uuid.uuid4().hex[:8],'Scientific layout · v0.25')
    reports=[('segments','Состояние множителя',segments(),r'$$\boxed{D_t\leq\sum_i 2^{\rho_i(t)} w_i^{2c_i(t)}}$$'),('cube','Структура и попарная свёртка',cube_compare(),r'$$\boxed{\rho\geq\frac{N}{2\log_2 N}}$$'),('aligned','Система ограничений',formula_report(),''),('locked','Совместное исключение',locked(),'')]
    for name,title,doc,formula in reports:
        text='## '+title+'\n\n'+formula+'\n\n'+block(doc)+'\n\n*Демонстрация оформления.*'
        assert ok(a,'validate_message',text=text)['valid'],name
        if 'gui' in sys.argv:
            ok(a,'send_message',text=text,request_id=name)
            from live_v9 import wait_window,D,snap
            from Xlib import X
            w=wait_window()
            if w.get_attributes().map_state!=X.IsViewable:w.map();D.sync()
            time.sleep(2.0);snap(name+'.png')
    print('PASS: all four scientific fixtures admitted by the actual MCP semantic compiler; native captures if gui selected',flush=True)
if __name__=='__main__':main()
