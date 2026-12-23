"""Isolated Windows Rune/RaTeX pixel smoke (requires Pillow).
Run from this checkout: python tests/math_visual_probe.py target/<candidate>/debug/agent-chat.exe
The debug fixture uses an in-memory database, randomized loopback port and no model.
"""
import sys,json,time,uuid,os,subprocess,pathlib,base64,io
from PIL import Image
sys.path.insert(0,"tests")
import http_acceptance as mcp
root=pathlib.Path.cwd()
exe=pathlib.Path(sys.argv[1]).resolve(strict=True)
base=exe.parent.parent
if not exe.is_relative_to(root/"target") or exe==root/"target/debug/agent-chat.exe":
    raise ValueError("Provide a staged debug candidate in a separate target subdirectory, not the stock EXE")
label="VERIFIED"
def ink_bands(png):
    im=Image.open(io.BytesIO(png)).convert("RGB")
    rows={}
    for y in range(im.height):
        for x in range(im.width):
            if (v:=im.getpixel((x,y))[0])>75:
                rows.setdefault(y,[]).append((x,v))
    groups=[]
    for y,pixels in rows.items():
        if not groups or y-groups[-1][-1][0]>5:
            groups.append([])
        groups[-1].append((y,pixels))
    bands=[]
    for group in groups:
        xs=[x for _,pixels in group for x,_ in pixels]
        vals=[v for _,pixels in group for _,v in pixels]
        bands.append((min(xs),max(xs),max(vals),group[0][0],group[-1][0]))
    return bands
uid=str(uuid.uuid4())
ready=pathlib.Path("target/harness-smoke")/uid/"ready.json"
env=dict(os.environ,AGENT_CHAT_PORT="0",AGENT_CHAT_DB=":memory:",AGENT_CHAT_CPU_ONLY="1")
si=subprocess.STARTUPINFO()
si.dwFlags|=subprocess.STARTF_USESHOWWINDOW
si.wShowWindow=0
p=subprocess.Popen([exe,"--harness-smoke",uid],env=env,startupinfo=si,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
try:
    until=time.monotonic()+12
    while not ready.exists():
        if p.poll() is not None: raise RuntimeError(f"fixture start exit={p.returncode}")
        if time.monotonic()>until: raise RuntimeError("fixture ready timeout")
        time.sleep(.04)
    meta=json.loads(ready.read_text())
    assert meta["database"]=="memory" and not meta["models_started"] and meta["url"].startswith("http://127.0.0.1:")
    handoff=json.loads(ready.with_name("leader.handoff.json").read_text())
    mcp.BASE=meta["url"]
    cli=mcp.Client()
    outcome=cli.call("managed_connect",run_id=handoff["run_id"],invitation=handoff["invitation"],accept_role="leader")
    assert not outcome.get("isError"),"fixture connect refused"
    s=outcome["structuredContent"]
    auth=dict(run_id=handoff["run_id"],runtime_token=s["runtime_token"])
    info=cli.call("managed_status",**auth)
    assignment=info["structuredContent"]["assignment"]
    assert assignment is not None,"fixture no assignment"
    auth["assignment_id"]=assignment["id"]
    formulas={
     "short":r"\frac{\sin^2 \theta+\cos^2\theta}{1+\sqrt{n}}=y",
     "long":r"\int_{-\infty}^{\infty}\frac{e^{-x^2/2}}{\sqrt{2\pi}}\,dx=\frac{\sum_{k=1}^n (x_k-\bar{x})^2}{n-1}+\prod_{j=1}^m (1+\alpha_j)",
     "rows":r"\frac{\sin^2\theta+\cos^2\theta}{1+\sqrt{n}}=y \\ E=mc^2",
     "aligned":r"\begin{aligned}\alpha+\beta+\gamma+\delta &= {\frac{1}{n}\sum_{k=1}^{n} x_k} \\ q &= \sqrt{\frac{a}{b}}\end{aligned}",
    }
    def preview(width,jsx):
        result=cli.call("managed_preview_ui",**auth,jsx=jsx,width=width,height=240)
        assert not result.get("isError"),"fixture preview refused"
        return base64.b64decode(next(x["data"] for x in result["content"] if x["type"]=="image"))
    for name,tex in formulas.items():
        jsx=f"<Document><Text>Equation typography</Text><Math>{tex}</Math><Text>Text reference Aa 123</Text></Document>"
        _=preview(720,jsx)
        time.sleep(.28)
        for width in (720,240):
            png=preview(width,jsx)
            (base/f"{label}-{name}-{width}.png").write_bytes(png)
            all_bands=ink_bands(png)
            bands=all_bands[1:-1]
            assert bands,"expected heading, rendered formula and trailing prose"
            lo=min(x[0] for x in bands)
            hi=max(x[1] for x in bands)
            peak=max(x[2] for x in bands)
            assert abs((lo+hi+1)/2-width/2)<4,(name,width,bands)
            assert 0<lo<hi<width-1,(name,width,bands)
            assert peak>=231,(name,width,bands)
            # A single-line literal fallback cannot pass for these fractions,
            # roots and large operators. Leave both vertical edges unclipped.
            assert max(x[4] for x in bands)-min(x[3] for x in bands)>28,(name,width,bands)
            if name=="rows":
                # This known fixture's second equation is shorter; it used
                # to inherit the left edge of the first row.
                im=Image.open(io.BytesIO(png)).convert("RGB")
                end=max(b[4] for b in bands)
                xs=[x for y in range(end-15,end+1) for x in range(width)
                    if im.getpixel((x,y))[0]>90]
                assert xs and abs((min(xs)+max(xs)+1)/2-width/2)<4,(width,xs[:4])
            print(label,name,width,"bounds/peak",bands)
    sentence="<Text>Start with the polynomial.</Text>"
    follow="<Text>Now compare the forms.</Text>"
    first=r"<Math>f(x)=x^2+2x+1</Math>"
    second=r"<Math>g(x)=(x+1)^2</Math>"
    for name,blocks in (("single",first),("adjacent",first+second)):
        jsx=f"<Document>{sentence}{blocks}{follow}</Document>"
        _=preview(720,jsx);time.sleep(.28)
        for width in (720,240):
            png=preview(width,jsx)
            bands=ink_bands(png)
            assert len(bands)==(3 if name=="single" else 4),(name,width,bands)
            gaps=[b[3]-a[4]-1 for a,b in zip(bands,bands[1:])]
            assert all(28<=gap<=38 for gap in (gaps[0],gaps[-1])),(name,width,gaps)
            if name=="adjacent":
                assert 26<=gaps[1]<=35,(name,width,gaps)
            (base/f"spacing-{name}-{width}.png").write_bytes(png)
            print("spacing",name,width,gaps)
    src=r"Inline formula $\theta^2 + \sqrt{x}$ between words."
    jsx='<Document><Markdown text='+json.dumps(src)+' /></Document>'
    _=preview(720,jsx);time.sleep(.30)
    inline=preview(720,jsx)
    (base/f"{label}-inline.png").write_bytes(inline)
    inline_pixels=Image.open(io.BytesIO(inline)).convert("RGB")
    assert max(inline_pixels.getpixel((x,y))[0] for x in range(94,149) for y in range(20))>=231
finally:
    if p.poll() is None: p.terminate()
    p.wait(timeout=10)
    for name in ('leader.handoff.json','worker.handoff.json','audit.handoff.json','controller.private.json'):
        ready.with_name(name).unlink(missing_ok=True)
