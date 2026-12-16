"""MCP/native-window regression for local image snapshots. Uses a fresh test database."""
import hashlib, json, os, sqlite3, sys, tempfile, time
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw
from http_acceptance import Client
from live_v9 import wait_window, snap, tool


def fixture(path):
    import math
    im=Image.new('RGB',(1400,800),'#101924')
    d=ImageDraw.Draw(im)
    from PIL import ImageFont
    font='/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'
    bold='/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf'
    d.text((70,50),'Rendered research artifact',font=ImageFont.truetype(bold,43),fill='#e8f1fa')
    d.text((72,110),'Illustrative signal • image generated on the local PC',font=ImageFont.truetype(font,24),fill='#8da6bf')
    for i in range(7):
        y=200+i*74;d.line((100,y,1320,y),fill='#2b3d4d',width=2)
        d.text((35,y-12),f'{1-i/3:.1f}',font=ImageFont.truetype(font,19),fill='#8da6bf')
    for i in range(13):
        x=100+i*100;d.line((x,200,x,645),fill='#263646',width=2)
        d.text((x-8,665),str(i),font=ImageFont.truetype(font,19),fill='#8da6bf')
    for f,c in [(lambda x:math.sin(x*2.7)*math.exp(-x/10),'#8fbdff'),(lambda x:0.6*math.cos(x*1.6)*math.exp(-x/12),'#63d6bd')]:
        d.line([(100+i,420-int(215*f(i/100))) for i in range(1201)],fill=c,width=6)
    d.rounded_rectangle((950,155,1325,192),radius=13,fill='#1d3043');d.text((967,160),'PNG snapshot · local path',font=ImageFont.truetype(font,22),fill='#a6ccf8')
    d.text((100,735),'Demo data / not a benchmark',font=ImageFont.truetype(font,22),fill='#8da6bf')
    im.save(path)


def seed():
    wait_window();a=Client();a.connect('image-demo','Research agent');time.sleep(.4);before=snap('before.png')
    with tempfile.TemporaryDirectory() as td:
        p=Path(td)/'research-result.png';fixture(p);raw=p.read_bytes();assert len(raw)>18000
        bad=Path(td)/'bad.png';bad.write_text('not image')
        assert a.tool('send_image',path=str(bad),request_id='bad').get('isError')
        assert a.tool('send_image',path='relative.png',request_id='relative').get('isError')
        b=Client();b.connect('image-demo-other','Other agent');assert b.call('send_image',agent_id='image-demo',session_token=b.credentials['session_token'],path=str(p),request_id='bad-auth').get('isError')
        tool(a,'set_agent_activity',state='working',detail='Rendering screenshot',ttl_ms=30000)
        args=dict(path=str(p),request_id='image-demo-1',caption='## Local render\nThe result is attached directly from its path on the PC. No Base64 in the MCP request.',kind='intermediate')
        first=tool(a,'send_image',**args);time.sleep(2);after=snap('image.png');assert ImageChops.difference(before,after).getbbox()
        p.unlink();assert tool(a,'send_image',**args)==first
        assert a.tool('send_image',**dict(args,caption='collision')).get('isError')
        assert a.tool('send_message',request_id=args['request_id'],text=args['caption'],kind='intermediate').get('isError')
        assert tool(a,'agent_status')['activity']['state']=='working'
        with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
            info,stored=db.execute('SELECT info,bytes FROM message_images WHERE message_id=?',(first['id'],)).fetchone()
            assert stored==raw and json.loads(info)['sha256']==hashlib.sha256(raw).hexdigest()
            assert 'local_path' not in json.loads(info)
            assert db.execute('SELECT count(*) FROM messages').fetchone()[0]==1
            assert db.execute('SELECT count(*) FROM messages WHERE role="user"').fetchone()[0]==0
        time.sleep(.5);snap('source-deleted.png')
        print('PASS: authenticated unsolicited local PNG, >18 KiB, exact snapshot, invalid paths/format, isolation, no user input, retry after deletion and request collision',len(raw),flush=True)
    # Store only in the temporary test directory; never package session tokens.
    Path(os.environ['AC11_TEST_CREDENTIALS']).write_text(json.dumps(a.credentials))


def restore():
    wait_window();time.sleep(2);snap('restored.png')
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute('SELECT count(*) FROM message_images').fetchone()[0]==1
    print('PASS: image snapshot present on restart',flush=True)

if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    else:restore()
