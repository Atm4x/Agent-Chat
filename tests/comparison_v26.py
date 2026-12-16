"""Disposable MCP + native Rune comparison acceptance. Never use a live user DB."""
import json, os, sys, tempfile, time
from pathlib import Path
from PIL import Image, ImageDraw
from http_acceptance import Client

def ok(client, tool, **args):
    result=client.tool(tool,**args)
    assert not result.get('isError'),result
    return result['structuredContent']

def fixture(path, after=False, size=(1200,800)):
    im=Image.new('RGB',size,'#163c57' if not after else '#37592e')
    d=ImageDraw.Draw(im)
    for x in range(0,size[0],100):d.line((x,0,x,size[1]),fill='#7498b1' if not after else '#99ba83',width=3)
    for y in range(0,size[1],100):d.line((0,y,size[0],y),fill='#7498b1' if not after else '#99ba83',width=3)
    d.rectangle((100,100,300,300),fill='#e8a43a' if not after else '#d76c66')
    d.ellipse((650,250,1000,600),fill='#97c1fa' if not after else '#d8ef93')
    d.rectangle((100,650,400,750),fill='#dadada')
    d.text((110,665),'BEFORE' if not after else 'AFTER',fill='#111111',font_size=44)
    im.save(path)

def fence(before,after,**extra):
    return '```agent-ui\n'+json.dumps({'type':'image_comparison','spec':dict(before_message_id=before,after_message_id=after,**extra)})+'\n```'

def seed():
    a=Client();a.connect('compare-v26','A · Image comparison')
    with tempfile.TemporaryDirectory() as td:
        p=Path(td)/'before.png';q=Path(td)/'after.png';fixture(p);fixture(q,True)
        before=ok(a,'send_image',path=str(p),request_id='before',kind='intermediate')['id']
        after=ok(a,'send_image',path=str(q),request_id='after',kind='intermediate')['id']
        b=Client();b.connect('compare-v26-other','B · Other chat')
        foreign=ok(b,'send_image',path=str(q),request_id='foreign')['id']
        text=fence(before,after,before_label='Original render',after_label='Revised render')
        assert ok(a,'validate_message',text=text)['valid']
        assert not ok(b,'validate_message',text=text)['valid']
        assert b.tool('send_message',text=text,request_id='foreign',force=True).get('isError')
        for i,bad in enumerate([fence(before,foreign),fence(before,2**63-1), '\n\n'.join([text]*5)]):
            assert not ok(a,'validate_message',text=bad)['valid']
            assert a.tool('send_message',text=bad,request_id=f'bad{i}',force=True).get('isError')
        assert a.tool('send_image',path=str(p),caption=fence(before,foreign),request_id='bad-caption').get('isError')
        p.unlink();q.unlink()
        message='## Render comparison\n\n'+text
        mid=ok(a,'send_message',text=message,request_id='comparison')['id']
        assert ok(a,'send_message',text=message,request_id='comparison')['id']==mid
        assert not ok(a,'validate_message',text=fence(before,mid))['valid']
    print('PASS: actual immutable PNG imports, deletion before comparison send, same-chat reference, cross-chat and unknown/non-image IDs, force and caption checks, four-block bound, exact retry',flush=True)

def gui():
    from live_v9 import D,wait_window,snap
    from Xlib import X
    w=wait_window()
    if w.get_attributes().map_state!=X.IsViewable:w.map();D.sync()
    w.configure(x=0,y=0,width=1440,height=1000);D.sync();time.sleep(1)
    snap('collapsed.png')

if __name__=='__main__':
    seed()
    if 'gui' in sys.argv:gui()
