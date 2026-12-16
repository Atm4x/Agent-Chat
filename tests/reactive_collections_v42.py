"""Disposable native/MCP fixture for collection state and reusable UI."""
import json, os, sys, time, sqlite3
from http_acceptance import Client

def var(name): return {'var':name}
def action(label, op, **args):
    return {'type':'button','label':label,'action':{'kind':'edit_collection','dataset':'runs','edit':{'op':op,**args}}}
def fixture():
    return {'type':'document','datasets':{'runs':{'schema':{'name':'text','score':'number'},'capacity':4,'rows':[{'id':'alpha','values':{'name':'Alpha','score':2}},{'id':'beta','values':{'name':'Beta','score':5}}]}},'components':{'Run':{'parameters':['name','score'],'children':[{'type':'box','style':{'background':'panel','padding':12,'radius':10},'children':[{'type':'text','text':{'param':'name'},'tone':'heading'},{'type':'value','label':'Score','value':{'param':'score'}},{'type':'row','children':[action('+1','update',id=var('item_id'),values={'score':{'op':'add','args':[var('item_score'),1]}}),action('Move','move',id=var('item_id')),action('Remove','remove',id=var('item_id'))]}]}]}},'children':[{'type':'repeat','dataset':'runs','style':{'direction':'grid','columns':2,'gap':10},'children':[{'type':'component','name':'Run','id':'run','args':{'name':'{{item_name}}','score':var('item_score')}}]},{'type':'data_table','dataset':'runs','columns':[{'field':'name','label':'Run'},{'field':'score','label':'Score'}]},{'type':'row','children':[action('Add Gamma','insert',id='gamma',values={'name':'Gamma','score':8}),action('Clear','clear'),{'type':'button','label':'Reset','action':{'kind':'reset'}}]}]}
def block(doc):return '```agent-ui\n'+json.dumps(doc,separators=(',',':'))+'\n```'
def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
    return json.loads(row[0])[0].get('collections',{}).get('runs') if row else None
if __name__=='__main__':
    a=Client();a.connect('collections-v42','Reactive collections');doc=fixture()
    assert a.tool('validate_message',text=block(doc))['structuredContent']['valid']
    a.send('### Reactive collection\n\n'+block(doc));print('PASS MCP compile and send',flush=True)
    if 'gui' in sys.argv:
        from live_v9 import D,wait_window,snap
        from Xlib import X
        w=wait_window();w.map();w.configure(width=1400,height=1000);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5);snap('initial.png')
        from visual_v9 import click
        def expect(ids,scores):
            rows=state(); assert rows is not None, 'No persisted collection'
            assert [r['id'] for r in rows]==ids,rows
            assert [r['values']['score'] for r in rows]==scores,rows
            print(rows,flush=True)
        click(609,263);expect(['alpha','beta'],[3,5])
        click(678,263);expect(['beta','alpha'],[5,3]);snap('reordered.png')
        click(1000,483);expect(['beta','alpha','gamma'],[5,3,8]);snap('inserted.png')
        click(765,263);expect(['alpha','gamma'],[3,8]);snap('updated.png')
        print('PASS native update, reorder, insert, remove; card and table use one persisted collection',flush=True)
