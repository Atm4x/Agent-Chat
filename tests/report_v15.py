"""Visual report fixture and MCP admission tests. Data is illustrative, not a new experiment."""
import json, os, sys, time
from http_acceptance import Client

def box(children, **style): return {'type':'box','style':style,'children':children}
def txt(text, **style): return {'type':'typography','spec':dict(text=text,**style)}
def label(text,at,size,**style): return dict(text=text,at=at,size=size,**style)
def shape(id,geometry,**style): return dict(id=id,geometry=geometry,**style)
def frame(children):return box(children,padding=16,radius=12,background='surface',border={'color':'edge'},gap=12)
def report():
    checks=[('Полные случайные системы','420/420'),('Проверки ядер главных подматриц','27 720/27 720'),('Пфаффианные фильтры','93 452/93 452'),('Тождества модифицированных миноров','199 416/199 416'),('Восстановление свидетелей','5 675/5 675'),('Поглощение линейного наблюдения','19 988/19 988')]
    lines=[box([box([txt(name)],flex=1),box([txt(value,tone='success',weight=650,tabular=True,nowrap=True,align='end')],width='fit')],direction='row',align='center',gap=16) for name,value in checks]
    return frame(lines+[{'type':'divider'},box([box([txt('386',size=30,weight=650,tabular=True),txt('SAT',tone='muted',size=12)],flex=1,gap=2),box([txt('34',size=30,weight=650,tabular=True),txt('UNSAT',tone='muted',size=12)],flex=1,gap=2)],direction='row'),{'type':'segment_bar','spec':{'segments':[{'label':'SAT','value':386,'color':'#169b55'},{'label':'UNSAT','value':34,'color':'#d8444b'}], 'height':10}},txt('Все 420 решений совпали с независимым полным перебором.',tone='muted',size=13)])
def flow():
    def block(title,desc=None,fill=None,flex=None):
        st=dict(padding=12,radius=9,align='center',gap=4,border={'color':'edge'})
        if fill:st['background']=fill
        if flex:st['flex']=flex
        return box([txt(title,size=17,weight=650,align='center')]+([txt(desc,size=12,tone='muted',align='center')] if desc else []),**st)
    arr=txt('↓',align='center',tone='muted',size=20)
    return frame([block('Markdown / Agent UI'),arr,block('Message Parser','Единая структура сообщения','panel'),arr,block('Semantic Compiler','Типы · переменные · выражения · ограничения','panel'),arr,box([block('MCP Validation','Проверка отправки',flex=1),block('Rune Runtime','Визуализация',flex=1)],direction='row',gap=8)])
def venn():
    shapes=[shape(id,{'kind':'circle','center':xy,'radius':92},fill=fill,stroke=stroke,stroke_width=1.5) for id,xy,fill,stroke in [('d1',[204,113],'#3269d81a','#5289e8'),('d2',[336,113],'#16a34a17','#28b568'),('d3',[270,205],'#e99b2619','#d49b48')]]
    shapes += [shape('no',{'kind':'circle','center':[270,150],'radius':12},stroke='#d8444b'),shape('slash',{'kind':'polyline','points':[[262,158],[278,142]]},stroke='#d8444b')]
    labels=[label('D₁',[142,65],[100,32],font_size=21),label('D₂',[308,65],[100,32],font_size=21),label('D₃',[220,242],[100,32],font_size=21),label('✓',[225,92],[90,30],font_size=27,color='success'),label('✓',[167,170],[90,32],font_size=27,color='success'),label('✓',[288,170],[90,32],font_size=27,color='success')]
    return frame([{'type':'graphics','spec':{'width':540,'height':310,'transparent':True,'centered':True,'shapes':shapes,'labels':labels}},txt('Все три попарных пересечения существуют, но совместного свидетеля нет. Схематическое изображение контрпримера.',tone='muted',size=13)])
def matrix():
    shapes=[]
    for id,at,size,fill,stroke in [('j',[12,12],[220,162],'#14191f','#75808d'),('ct',[240,12],[110,162],'#112033','#5289e8'),('c',[12,182],[220,45],'#112033','#5289e8'),('zero',[240,182],[110,45],'#101317','#75808d')]:
        shapes.append(shape(id,{'kind':'rounded_rect','at':at,'size':size,'radius':7},fill=fill,stroke=stroke,stroke_width=1.5))
    shapes += [shape('bracket',{'kind':'polyline','points':[[362,12],[372,12],[372,227],[362,227]]},stroke='#e9edf2'),shape('arrow',{'kind':'polyline','points':[[382,120],[402,120]]},stroke='#89939f',dash=[5,3],arrow_end=True)]
    labels=[dict(tex='J',at=[48,38],size=[146,68],font_size=26),label('Исходная сеть',[30,110],[185,30],font_size=13),dict(tex='C^\\top',at=[252,63],size=[86,56],font_size=22),dict(tex='C',at=[85,189],size=[75,30],font_size=16),dict(tex='0',at=[270,189],size=[50,30],font_size=16),label('Единая\nматрица',[408,82],[118,75],font_size=14)]
    return frame([{'type':'graphics','spec':{'width':540,'height':240,'transparent':True,'centered':True,'shapes':shapes,'labels':labels}},txt('Внешние наблюдения встроены непосредственно в матрицу.',tone='muted',size=13)])
def table():
    return {'type':'table','style':'plain','weights':[1.6,1], 'columns':['Направление','Вердикт'], 'rows':[['Поиск неизвестного principal pivot','Устранён'],['Граничный пфаффианный критерий','GO — доказан'],['Восстановление SAT-свидетеля','GO — доказано'],['Попарное склеивание дельта-матроидов','STOP'],['Совместное пересечение','GO — исследовать']]}
def block(doc):return '```agent-ui\n'+json.dumps(doc,ensure_ascii=False)+'\n```'
def check(a):
    for f in [report,flow,venn,matrix,table]:
        r=a.tool('validate_message',text=block(f()))['structuredContent'];assert r['valid'],r
    bad=[box([],flex=1,width='fit'),txt('bad',size=90),{'type':'segment_bar','spec':{'segments':[{'label':'bad','value':{'var':'unknown'},'color':'success'}]}}, {'type':'graphics','spec':{'width':200,'height':200,'labels':[dict(at=[0,0],size=[100,50],text='a',tex='x')]}}, {'type':'box','style':{},'children':[{'type':'value','label':'bad','value':{'var':'unknown'}}]}]
    for n in bad:
        msg=block(n);r=a.tool('validate_message',text=msg)['structuredContent'];assert not r['valid'],r
        assert a.tool('send_message',text=msg,request_id='invalid-'+str(bad.index(n))).get('isError')
    print('PASS: five report fixtures validated; invalid sizing, typography, segment binding, label and nested binding rejected',flush=True)
def main():
    a=Client();a.connect('scientific-v15-'+__import__('uuid').uuid4().hex[:8],'Scientific reports');check(a)
    if len(sys.argv)>1 and sys.argv[1]=='server':return
    from live_v9 import wait_window,snap,tool
    wait_window();time.sleep(.4)
    for name,title,fn in [('verification','Фактическая верификация',report),('flow','Архитектурная схема',flow),('venn','Попарная совместимость',venn),('matrix','Блочная матрица',matrix),('table','Направления исследования',table)]:
        msg='## '+title+'\n\n'+('Строим расширенную матрицу:\n\n$$ B=\\begin{pmatrix}J&C^\\top\\\\C&0\\end{pmatrix} $$\n\n' if name=='matrix' else '')+block(fn())+'\n\n*Демонстрация оформления.*'
        tool(a,'send_message',text=msg,request_id=name);time.sleep(2.5 if name=='matrix' else 1.1);snap(name+'.png')
    print('PASS: five incoming report fixtures rendered with no user input',flush=True)
if __name__=='__main__':main()
