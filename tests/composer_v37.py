"""Native clipboard roundtrip with X11 clipboard selection owner and real Ctrl+V.
Run on disposable Agent Chat/Xvfb with AGENT_CHAT_URL and AC37_PROJECT_ROOT.
"""
import base64, hashlib, io, os, queue, select, threading, time
from pathlib import Path
from Xlib import X, Xatom, display, protocol
from PIL import Image, ImageDraw
from live_v9 import D, wait_window, snap, tool
from http_acceptance import Client
import pyautogui as pg

class Clipboard:
    def __init__(self):
        self.tasks=queue.Queue();self.ready=threading.Event();self.thread=threading.Thread(target=self.serve,daemon=True);self.thread.start();assert self.ready.wait(3)
    def serve(self):
        d=display.Display();w=d.screen().root.create_window(1,1,1,1,0,d.screen().root_depth,X.InputOutput,X.CopyFromParent);clip=d.intern_atom('CLIPBOARD');targets=d.intern_atom('TARGETS');payload={};self.ready.set()
        while True:
            try:
                forms,done=self.tasks.get_nowait();payload={d.intern_atom(k):v for k,v in forms.items()};w.set_selection_owner(clip,X.CurrentTime);d.sync();done.set()
            except queue.Empty:pass
            if not d.pending_events():select.select([d.fileno()],[],[],.02);continue
            event=d.next_event()
            if event.type!=X.SelectionRequest:continue
            prop=event.property or event.target;req=event.requestor
            if event.target==targets:req.change_property(prop,Xatom.ATOM,32,[targets,*payload.keys()])
            elif event.target in payload:req.change_property(prop,event.target,8,payload[event.target])
            else:prop=X.NONE
            req.send_event(protocol.event.SelectionNotify(time=event.time,requestor=req,selection=event.selection,target=event.target,property=prop),event_mask=0);d.flush()
    def paste(self,forms):
        done=threading.Event();self.tasks.put((forms,done));assert done.wait(3);pg.hotkey('ctrl','v');time.sleep(.7)

root=Path(os.environ['AC37_PROJECT_ROOT']).resolve();root.mkdir(exist_ok=True,parents=True)
w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(.4)
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):pg.click(x+origin.x,y+origin.y);time.sleep(.3)

a=Client();a.connect('clipboard-a','A Clipboard');b=Client();b.connect('clipboard-b','B Other chat');time.sleep(.8);click(90,122);snap('initial.png')
clip=Clipboard();click(650,860);clip.paste({'UTF8_STRING':b'Inspect this screenshot.','text/plain;charset=utf-8':b'Inspect this screenshot.'});snap('text.png')
paths=[root/'source archive.zip',root/'copied image.png'];paths[0].write_bytes(b'file bytes never sent');paths[1].write_bytes(b'not even a valid image; only path')
clip.paste({'text/uri-list':('\r\n'.join(p.as_uri() for p in paths)+'\r\n').encode(),'UTF8_STRING':b'FILE MANAGER FALLBACK MUST NOT BE INSERTED'});snap('files.png')
assert tool(a,'read_inbox')['messages']==[]
img=Image.new('RGB',(480,280),'#0c1826');draw=ImageDraw.Draw(img);draw.rectangle((20,20,460,260),outline='#88b7f6',width=4);draw.rectangle((55,55,425,135),fill='#218b87');draw.text((75,85),'Clipboard screenshot fixture',fill='white');buf=io.BytesIO();img.save(buf,format='PNG');png=buf.getvalue()
clip.paste({'image/png':png});time.sleep(.5);snap('mixed-draft.png');assert tool(a,'read_inbox')['messages']==[]
click(450,808);time.sleep(.5);preview=snap('preview.png');assert preview.getpixel((10,10))!=Image.open(Path(os.environ['AGENT_CHAT_EVIDENCE'])/'mixed-draft.png').getpixel((10,10)), 'Expected full-window native image preview'
pg.press('escape');time.sleep(.3);snap('preview-closed.png');click(599,808);snap('removed.png');assert tool(a,'read_inbox')['messages']==[]
click(650,860);clip.paste({'image/png':png});time.sleep(.4);snap('reattached.png')
click(90,173);snap('other-chat.png');click(90,122);snap('restored.png');click(1194,861);time.sleep(.7);snap('sent.png')
page=tool(a,'read_inbox');assert len(page['messages'])==1,page;m=page['messages'][0];assert m['content'][0]['text']=='Inspect this screenshot.',m;assert m['attachments']==[str(p) for p in paths],m;assert m['image']['sha256']==hashlib.sha256(png).hexdigest(),m;assert m['image'].get('local_path') is None
r=a.tool('read_message_image',message_id=m['message_id']);assert not r.get('isError'),r;image=next(c for c in r['content'] if c['type']=='image');assert base64.b64decode(image['data'])==png;assert r['structuredContent']['preview']['original'];assert '_image_data' not in r['structuredContent'];assert b.tool('read_message_image',message_id=m['message_id']).get('isError');assert tool(b,'read_inbox')['messages']==[]
tool(a,'ack_inbox',through_revision=page['inbox_revision']);print('PASS: native text, file list and raster paste; no autosend; per-chat draft; one message with original PNG bytes and paths; scoped MCP image read',flush=True)
# Image-only publication from the same existing composer.
click(650,860);clip.paste({'image/png':png});time.sleep(.5);snap('image-only-draft.png');click(1194,861);time.sleep(.5);page=tool(a,'read_inbox');assert len(page['messages'])==1,page;assert page['messages'][0]['content'][0]['text']=='';assert page['messages'][0]['attachments']==[];assert page['messages'][0]['image']['sha256']==hashlib.sha256(png).hexdigest();print('PASS: image-only message',flush=True)
