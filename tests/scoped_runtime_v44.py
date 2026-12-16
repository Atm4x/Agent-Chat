"""Disposable native/MCP scoped-state and typed event fixture."""
import json, os, sys, time, sqlite3
from http_acceptance import Client

def var(name): return {'var':name}
def local(name): return {'local':name}
def binding(name): return {'local_name':name}
def op(name,*args): return {'op':name,'args':list(args)}
def edit(label,kind,**args):
    return {'type':'button','label':label,'action':{'kind':'edit_collection','dataset':'runs','edit':{'op':kind,**args}}}
def fixture():
    return {'type':'document','state':{'updates':0,'show_beta':True},
        'datasets':{'runs':{'schema':{'name':'text','weight':'number'},'capacity':3,'rows':[
            {'id':'alpha','values':{'name':'Alpha','weight':1}},
            {'id':'beta','values':{'name':'Beta','weight':2}}]}},
        'components':{'Run':{'state':{'enabled':False,'count':0,'note':''},'children':[
            {'type':'box','style':{'background':'panel','padding':12,'radius':10},'children':[
                {'type':'text','text':'{{item_name}}','tone':'heading'},
                {'type':'checkbox','var':binding('enabled'),'label':'Enabled','on_change':{
                    'local.count':op('add',local('count'),var('item_weight')),
                    'updates':op('add',var('updates'),1)}},
                {'type':'value','label':'Local count','value':local('count')},
                {'type':'input','var':binding('note'),'label':'Notes','placeholder':'Per-row state'},
                {'type':'row','children':[edit('Move','move',id=var('item_id')),edit('Remove','remove',id=var('item_id'))]}
            ]}]}},
        'children':[
            {'type':'value','label':'Shared updates','value':var('updates')},
            {'type':'checkbox','var':'show_beta','label':'Show Beta'},
            {'type':'repeat','dataset':'runs','filter':op('or',var('show_beta'),op('not',op('eq',var('item_id'),'beta'))),'style':{'direction':'grid','columns':2,'gap':10},'children':[{'type':'component','name':'Run','id':'run'}]},
            edit('Restore Alpha','insert',id='alpha',values={'name':'Alpha','weight':1}),
        ]}
def block(doc):return '```agent-ui\n'+json.dumps(doc,separators=(',',':'))+'\n```'
def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
    return json.loads(row[0])[0] if row else {'vars':{},'instance_vars':{},'collections':{}}
def local_values(row):
    prefix='@runs/'+row.encode().hex()+'/'
    return {k.rsplit('/',1)[1].removeprefix('__cmp_run_'):v for k,v in state().get('instance_vars',{}).items() if k.startswith(prefix)}
if __name__=='__main__':
    cmd=sys.argv[1]
    if cmd=='seed':
        a=Client();a.connect('scoped-v44','Scoped components');doc=fixture()
        assert a.tool('validate_message',text=block(doc))['structuredContent']['valid']
        a.send('### Scoped reactive components\n\n'+block(doc));print('PASS MCP compile and send',flush=True)
        from live_v9 import D,wait_window,snap
        from Xlib import X
        w=wait_window();w.map();w.configure(width=1400,height=1000);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5);snap('initial.png')
    elif cmd=='click':
        from visual_v9 import click
        from live_v9 import snap
        click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4]);print(state(),flush=True)
    elif cmd=='type':
        from visual_v9 import click
        from live_v9 import D,snap
        from Xlib import X,XK
        from Xlib.ext import xtest
        click(int(sys.argv[2]),int(sys.argv[3]))
        for char in sys.argv[4]:
            code=D.keysym_to_keycode(XK.string_to_keysym('space' if char==' ' else char));xtest.fake_input(D,X.KeyPress,code);xtest.fake_input(D,X.KeyRelease,code)
        D.sync();time.sleep(.8);snap(sys.argv[5]);print(state(),flush=True)
    elif cmd=='exercise':
        from visual_v9 import click
        from live_v9 import D,snap
        from Xlib import X,XK
        from Xlib.ext import xtest
        click(455,297)
        assert local_values('alpha')=={'count':1.,'enabled':True}
        assert not local_values('beta') and state()['vars']['updates']==1
        click(851,297)
        assert local_values('beta')=={'count':2.,'enabled':True}
        assert local_values('alpha')['count']==1 and state()['vars']['updates']==2
        click(555,440)
        for char in 'alpha note':
            code=D.keysym_to_keycode(XK.string_to_keysym('space' if char==' ' else char))
            xtest.fake_input(D,X.KeyPress,code);xtest.fake_input(D,X.KeyRelease,code)
        D.sync();time.sleep(.8)
        assert local_values('alpha')['note']=='alpha note';snap('independent.png')
        click(677,488)
        assert [r['id'] for r in state()['collections']['runs']]==['beta','alpha']
        assert local_values('alpha')['note']=='alpha note';snap('reordered.png')
        click(443,215);assert not state()['vars']['show_beta'] and local_values('beta')['count']==2;snap('hidden.png')
        click(443,215);assert state()['vars']['show_beta'] and local_values('beta')['count']==2;snap('shown.png')
        print('PASS independent typed callbacks, live text input, row reorder, hidden row retains state, shared update count')
    elif cmd=='after-restart':
        from visual_v9 import click
        from live_v9 import D,wait_window,snap
        from Xlib import X
        w=wait_window();w.map();w.configure(width=1400,height=1000);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1)
        assert local_values('alpha')['note']=='alpha note' and local_values('beta')['count']==2
        snap('restored-final.png')
        click(1160,487)
        assert not local_values('alpha')
        assert [r['id'] for r in state()['collections']['runs']]==['beta'];snap('removed.png')
        click(497,547)
        assert [r['id'] for r in state()['collections']['runs']]==['beta','alpha']
        assert not local_values('alpha') and local_values('beta')['count']==2;snap('reinserted.png')
        with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
            assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
        print('PASS restart, removal, fresh reinsertion, zero user messages')
    elif cmd=='state':
        print(json.dumps(state(),indent=2));print('Alpha',local_values('alpha'),'Beta',local_values('beta'))
