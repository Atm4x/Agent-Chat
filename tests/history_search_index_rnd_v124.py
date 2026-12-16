#!/usr/bin/env python3
"""Disposable FTS5 R&D against the exact Agent Chat search SQL.

Use the project's bundled SQLite via LD_PRELOAD on Linux (see PROFILE.md).
This deliberately uses the messages table and its indexes, not the full Store.
No migration or candidate is enabled in the application.
"""
import argparse
import base64
import hashlib
import json
import multiprocessing
import os
import resource
import traceback
from pathlib import Path
import random
import re
import shutil
import sqlite3
import statistics
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
_source = (ROOT / 'src/store/history_store.rs').read_text()
_body = re.search(r'macro_rules! search_body \{ \(\) => \{ "(.*?)"', _source).group(1)
_tail = re.search(r'macro_rules! search_tail \{ \(\) => \{ "(.*?)"', _source).group(1)
SQL = 'WITH searchable AS (SELECT id,role,' + _body + ' AS body FROM messages WHERE agent=?1 AND id<?3' + _tail
BODY = SQL.split('SELECT id,role,', 1)[1].split(' AS body FROM messages', 1)[0]
INDEX_SQL = SQL.replace('SELECT id,role,', 'SELECT ac_search_fts.rowid AS id,role,', 1).replace(
    'FROM messages WHERE agent=?1 AND id<?3',
    'FROM ac_search_fts CROSS JOIN messages ON messages.id=ac_search_fts.rowid WHERE ac_search_fts MATCH ?5 AND agent=?1 AND ac_search_fts.rowid<?3', 1)
SIGNATURE_SQL = SQL.replace('SELECT id,role,', 'SELECT ac_search_sig.id AS id,role,', 1).replace(
    'FROM messages WHERE agent=?1 AND id<?3',
    'FROM ac_search_sig INDEXED BY ac_search_sig_agent_id CROSS JOIN messages ON messages.id=ac_search_sig.id WHERE ac_search_sig.agent=?1 AND ac_search_sig.id<?3 AND ac_may_contain(ac_search_sig.bits,ac_query_key(lower(?2))) AND messages.agent=?1', 1)
MULTI_SQL = SIGNATURE_SQL.replace('ac_may_contain(', 'ac_multi_may_contain(').replace('ac_query_key(', 'ac_multi_query_key(')
assert INDEX_SQL != SQL and SIGNATURE_SQL != SQL
MAX_ID = 2**63 - 1
BASE_SCHEMA = '''CREATE TABLE agents(id TEXT PRIMARY KEY,name TEXT NOT NULL,resume TEXT NOT NULL,session TEXT,seen INTEGER NOT NULL DEFAULT 0);
CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT,agent TEXT NOT NULL REFERENCES agents(id),role TEXT NOT NULL,text TEXT NOT NULL,request_id TEXT NOT NULL,UNIQUE(agent,role,request_id));
CREATE INDEX inbox ON messages(agent,role,id);
CREATE INDEX timeline_agent_id ON messages(agent,id);
CREATE INDEX timeline_message_id ON messages(agent,id) WHERE role<>'tool';'''
ASCII_FOLD = str.maketrans('ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'abcdefghijklmnopqrstuvwxyz')
RUST_WHITESPACE = '\t\n\v\f\r \u0085\u00a0\u1680' + ''.join(chr(i) for i in range(0x2000,0x200b)) + '\u2028\u2029\u202f\u205f\u3000'


def open_db(path, readonly=False):
    if readonly:
        db = sqlite3.connect(Path(path).resolve().as_uri() + '?mode=ro', uri=True, isolation_level=None)
        db.execute('PRAGMA query_only=ON')
    else:
        db = sqlite3.connect(path, isolation_level=None)
        db.execute('PRAGMA journal_mode=WAL')
        db.execute('PRAGMA foreign_keys=ON')
        db.execute('PRAGMA wal_autocheckpoint=0')
        db.execute('PRAGMA synchronous=FULL')
    if extension := os.environ.get('AC_SEARCH_SIGNATURE_EXTENSION'):
        db.enable_load_extension(True)
        try: db.load_extension(extension)
        finally: db.enable_load_extension(False)
    return db


def expression(scope):
    return re.sub(r'\b(role|text)\b', lambda m: scope + '.' + m.group(), BODY)


def install(db, detail):
    if detail in ('signature','multi'):
        return install_signature(db, detail)
    assert detail in ('none', 'full')
    db.execute('BEGIN IMMEDIATE')
    try:
        db.execute(f"CREATE VIRTUAL TABLE ac_search_fts USING fts5(body, tokenize='trigram case_sensitive 1', detail={detail}, content='', contentless_delete=1)")
        db.execute(f'INSERT INTO ac_search_fts(rowid,body) SELECT id,lower({BODY}) FROM messages')
        db.execute(f'''CREATE TRIGGER ac_search_insert AFTER INSERT ON messages BEGIN
            INSERT INTO ac_search_fts(rowid,body) VALUES(NEW.id, lower({expression('NEW')})); END''')
        db.execute('''CREATE TRIGGER ac_search_delete AFTER DELETE ON messages BEGIN
            DELETE FROM ac_search_fts WHERE rowid=OLD.id; END''')
        db.execute(f'''CREATE TRIGGER ac_search_update AFTER UPDATE OF id,role,text ON messages
            WHEN OLD.id IS NOT NEW.id OR lower({expression('OLD')}) IS NOT lower({expression('NEW')}) BEGIN
            DELETE FROM ac_search_fts WHERE rowid=OLD.id;
            INSERT INTO ac_search_fts(rowid,body) VALUES(NEW.id, lower({expression('NEW')})); END''')
        db.execute('COMMIT')
    except BaseException:
        db.execute('ROLLBACK')
        raise



def install_signature(db, detail):
    signature_fn = 'ac_multi_signature' if detail == 'multi' else 'ac_signature'
    db.execute('BEGIN IMMEDIATE')
    try:
        db.execute('CREATE TABLE ac_search_sig(id INTEGER PRIMARY KEY, agent TEXT NOT NULL, bits BLOB NOT NULL)')
        db.execute('CREATE INDEX ac_search_sig_agent_id ON ac_search_sig(agent,id)')
        db.execute(f'INSERT INTO ac_search_sig(id,agent,bits) SELECT id,agent,{signature_fn}(lower({BODY})) FROM messages')
        db.execute(f"""CREATE TRIGGER ac_search_insert AFTER INSERT ON messages BEGIN
            INSERT INTO ac_search_sig(id,agent,bits) VALUES(NEW.id,NEW.agent,{signature_fn}(lower({expression('NEW')}))); END""")
        db.execute('CREATE TRIGGER ac_search_delete AFTER DELETE ON messages BEGIN DELETE FROM ac_search_sig WHERE id=OLD.id; END')
        db.execute(f"""CREATE TRIGGER ac_search_update AFTER UPDATE OF id,agent,role,text ON messages
            WHEN OLD.id IS NOT NEW.id OR OLD.agent IS NOT NEW.agent OR lower({expression('OLD')}) IS NOT lower({expression('NEW')}) BEGIN
            UPDATE ac_search_sig SET id=NEW.id,agent=NEW.agent,bits={signature_fn}(lower({expression('NEW')})) WHERE id=OLD.id; END""")
        db.execute('COMMIT')
    except BaseException:
        db.execute('ROLLBACK')
        raise


def match_expression(query, detail):
    # Any true exact match must contain this contiguous non-NUL segment.
    # MATCH cannot encode NUL; short queries deliberately keep the exact scan.
    segment = max(query.translate(ASCII_FOLD).split('\0'), key=len)
    if len(segment) < 3:
        return None
    quote = lambda s: '"' + s.replace('"', '""') + '"'
    if detail == 'full':
        return quote(segment)
    # Bound query work. Even spacing includes both ends. Every gram is a
    # necessary condition, never a sufficient condition for a substring.
    last = len(segment) - 3
    offsets = {i * last // min(11, max(1, last)) for i in range(min(11, max(1, last)) + 1)}
    grams = dict.fromkeys(segment[i:i + 3] for i in sorted(offsets))
    return ' AND '.join(map(quote, grams))


def search(db, agent, query, before=MAX_ID, detail='scan'):
    query = query.strip(RUST_WHITESPACE)
    assert 1 <= len(query) <= 256
    args = (agent, query, before, 7)
    if detail in ('signature','multi'):
        candidate=SIGNATURE_SQL if detail == 'signature' else MULTI_SQL
        rows = db.execute(candidate if len(query.encode('utf-8')) >= 3 else SQL,args).fetchall()
    else:
        match = None if detail == 'scan' else match_expression(query, detail)
        rows = db.execute(INDEX_SQL if match is not None else SQL, args + (match,) if match is not None else args).fetchall()
    return [(i, role, excerpt.translate(str.maketrans('\n\r\t', '   '))) for i, role, excerpt in rows[:6]], len(rows) > 6


def all_pages(db, agent, query, detail):
    pages = []
    before = MAX_ID
    while True:
        page, more = search(db, agent, query, before, detail)
        pages.append((page, more))
        if not more:
            return pages
        assert page and page[-1][0] < before
        before = page[-1][0]


def verify(detail, folder):
    path = folder / f'parity-{detail}.sqlite'
    db = open_db(path)
    db.executescript(BASE_SCHEMA)
    db.executemany('INSERT INTO agents(id,name,resume) VALUES(?,?,?)', [(a,a,'fixture') for a in ('a','b')])
    values = ['Needle %_literal\nРусский', 'needle\x00XYZ', 'a\x00bc', '"quoted"', 'a\nb', '😀🧪😀', 'ÄBC', 'A\u0301B', 'ab\x00cd', 'before\0after', 'é É e\u0301', 'İIıi', 'the AND OR NOT NEAR phrase', 'foo---bar', 'aaaaaa', 'abc bcd cde', 'Long '+('QZ\"'*100), '\u001cabc', '\u001fABC']
    terms = ['needle', '%_', '%_literal', 'Рус', 'рус', 'РУССКИЙ', 'XYZ', 'a\0b', 'abc', '"qu', 'a\nb', '😀🧪😀', 'Äbc', 'äbc', 'a\u0301b', 'ab\0cd', 'after', 'é', 'É', 'e\u0301', 'İiı', 'AND OR', 'NOT', 'NEAR', 'foo---bar', 'aaaa', 'absent phrase', 'git status --short', 'git fetch --no-recurse-submodules origin', 'Remove file', 'bad JSON %_', 'needle\n/fixture', 'non-text', 'needle /', '\0', 'a', '"', 'x\0y', 'a\0bc', 'before\0after', 'path/', 'stdout', 'stderr', '/root', 'files', '😀🧪', '\u0001ab', 'a\u0001b', 'ab\u0001', 'abcde', 'QZ\"'*85, '\u001cabc', '\u001fABC', '\u2000needle\u3000']
    rng = random.Random(124)
    chars = 'abAB %_"\n\t\0\u0001éÉРус😀🧪'
    for _ in range(120):
        text = ''.join(rng.choices(chars, k=rng.randrange(3, 35)))
        values.append(text)
        for _ in range(2):
            at = rng.randrange(len(text)); phrase = text[at:at+rng.randrange(1,10)].strip(RUST_WHITESPACE)
            if phrase:
                terms.append(phrase)
    # Shared IDs interleave agents. Include both valid and malformed tool bodies.
    db.execute('BEGIN')
    for i, text in enumerate(values):
        for a in ('a','b'):
            db.execute('INSERT INTO messages(agent,role,text,request_id) VALUES(?,?,?,?)', (a,'agent',text,f'body-{i}'))
    payloads = [json.dumps({'operation':{'kind':kind,'path':'path/fixture','files':['files','non-text']},'root':'/root','stdout':'needle\nstdout\0after','stderr':'stderr'}, ensure_ascii=False) for kind in ('git_status','git_fetch_origin','delete_file','other')]
    payloads += ['bad JSON %_', json.dumps({'operation':{'command':'needle','path':'/fixture'},'stdout':'actual text'}), 'null', '[]', '{}']
    for i, text in enumerate(payloads):
        db.execute('INSERT INTO messages(agent,role,text,request_id) VALUES(?,?,?,?)', ('a','tool',text,f'tool-{i}'))
    db.execute('COMMIT')
    install(db, detail)
    terms = list(dict.fromkeys(t for t in terms if t.strip(RUST_WHITESPACE)))
    checks = 0
    def compare(reader, queries):
        nonlocal checks
        for a in ('a','b'):
            for term in queries:
                expected = all_pages(reader,a,term,'scan')
                actual = all_pages(reader,a,term,detail)
                assert actual == expected, (detail,a,repr(term),actual,expected)
                checks += len(actual)
    compare(db, terms)
    reader = open_db(path, True)
    reader.execute('BEGIN')
    old = search(reader,'a','needle',detail=detail)
    db.execute('BEGIN IMMEDIATE')
    db.execute("UPDATE messages SET text='revised XYZ' WHERE id=1")
    db.execute("UPDATE messages SET role='tool',text=? WHERE id=3", (payloads[0],))
    db.execute("UPDATE messages SET agent='b',request_id='moved' WHERE id=5")
    db.execute('UPDATE messages SET id=100000 WHERE id=7')
    db.execute('DELETE FROM messages WHERE id=9')
    db.execute("INSERT INTO messages(id,agent,role,text,request_id) VALUES(9,'a','agent','reused identifier XYZ','reused')")
    db.execute("DELETE FROM messages WHERE agent='b'")
    db.execute("DELETE FROM agents WHERE id='b'")
    db.execute("INSERT INTO agents(id,name,resume) VALUES('b','B again','fixture')")
    db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('b','agent','new needle','recreated')")
    db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('a','agent','new needle','added')")
    compare(db, terms[:50])
    assert search(reader,'a','needle',detail=detail) == old
    db.execute('ROLLBACK')
    assert search(db,'a','needle',detail=detail) == old
    compare(db, terms[:50])
    db.execute('BEGIN IMMEDIATE')
    db.execute("UPDATE messages SET text='revised XYZ' WHERE id=1")
    db.execute("UPDATE messages SET role='tool',text=? WHERE id=3", (payloads[0],))
    db.execute("UPDATE messages SET agent='b',request_id='moved' WHERE id=5")
    db.execute('UPDATE messages SET id=100000 WHERE id=7')
    db.execute('DELETE FROM messages WHERE id=9')
    db.execute("INSERT INTO messages(id,agent,role,text,request_id) VALUES(9,'a','agent','reused identifier XYZ','reused')")
    db.execute("DELETE FROM messages WHERE agent='b'")
    db.execute("DELETE FROM agents WHERE id='b'")
    db.execute("INSERT INTO agents(id,name,resume) VALUES('b','B again','fixture')")
    db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('b','agent','new needle','recreated')")
    db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('a','agent','new needle','added')")
    db.execute('COMMIT')
    assert search(reader,'a','needle',detail=detail) == old
    reader.execute('COMMIT')
    compare(reader,terms[:50]);reader.close()
    db.close();db=open_db(path,True);compare(db,terms[:50]);db.close()
    return {'detail':detail,'queries':len(terms),'page_checks':checks,'wal_snapshot':True,'rollback':True,'reopen':True}


def payload(n, output, status='succeeded'):
    return json.dumps({'operation':{'kind':'git_status'},'root':'/fixture','status':status,'stdout':f'heavy-record-{n:05}\n{output}','stderr':'fixture diagnostic abc bcd cde','elapsed_ms':4}, ensure_ascii=False, separators=(',',':'))


def seed(path, count, shape):
    db = open_db(path); db.executescript(BASE_SCHEMA)
    db.execute("INSERT INTO agents(id,name,resume) VALUES('a','A','fixture'),('b','B','fixture')")
    repeated=''.join(f'fixture output line {n:04}: {"x"*43}\n' for n in range(128))
    rng=random.Random(124)
    db.execute('BEGIN')
    for n in range(count):
        output = repeated if shape == 'repeated' else 'fixture output line 0000\n'+base64.b64encode(rng.randbytes(6700)).decode()
        db.execute('INSERT INTO messages(agent,role,text,request_id) VALUES(?,?,?,?)', ('a','tool',payload(n,output),f'call-{n}'))
        if n%97==0:
            db.execute('INSERT INTO messages(agent,role,text,request_id) VALUES(?,?,?,?)', ('b','agent','foreign fixture output line 0000',f'other-{n}'))
    db.execute('COMMIT'); db.execute('PRAGMA wal_checkpoint(TRUNCATE)'); db.close()
    return repeated


def timed(fn):
    a=time.perf_counter_ns(); b=time.process_time_ns(); result=fn(); return result,(time.perf_counter_ns()-a)/1e6,(time.process_time_ns()-b)/1e6


def size(path):
    return path.stat().st_size


def wal_size(path):
    wal=Path(str(path)+'-wal'); return wal.stat().st_size if wal.exists() else 0


def benchmark_terms(count,first_cohort=False):
    terms = [('rare_new',f'HEAVY-RECORD-{count-1:05}',MAX_ID,'a'),('rare_old','heavy-record-00000',MAX_ID,'a'),('absent','absent unique phrase',MAX_ID,'a'),('common','fixture output line 0000',MAX_ID,'a'),('short','x',MAX_ID,'a'),('short_missing','~',MAX_ID,'a'),('unicode_short_missing','界',MAX_ID,'a'),('grams_false_positive','abcde',MAX_ID,'a'),('older_page','fixture output line 0000',count//2,'a'),('foreign_dominance','fixture diagnostic abc',MAX_ID,'b')]
    if first_cohort:
        terms=[x for x in terms if x[0] not in ('short_missing','unicode_short_missing','foreign_dominance')]
    return terms


def rss_kib():
    with open('/proc/self/smaps_rollup') as f:
        return int(next(line.split()[1] for line in f if line.startswith('Rss:')))


def benchmark_arm(folder,seedpath,count,shape,detail,samples,repeated,expected,terms):
    base_bytes=size(seedpath)
    path=folder/f'{shape}-{count}-{detail}.sqlite';shutil.copyfile(seedpath,path);db=open_db(path)
    row={'count':count,'shape':shape,'detail':detail,'base_bytes':base_bytes}
    if detail!='scan':
        _,row['build_ms'],row['build_cpu_ms']=timed(lambda:install(db,detail))
    else: row['build_ms']=row['build_cpu_ms']=0
    row['build_wal_bytes']=wal_size(path);db.execute('PRAGMA wal_checkpoint(TRUNCATE)');row['indexed_bytes']=size(path)
    if detail in ('signature','multi'):
        row['signature_sizes']=db.execute('SELECT length(bits),count(*) FROM ac_search_sig GROUP BY length(bits)').fetchall()
    row['rss_after_build_kib']=rss_kib();row['peak_after_build_kib']=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    reader=open_db(path,True); timings={kind:[] for kind,_,_,_ in terms}
    for sample in range(samples+1):
        for j in range(len(terms)):
            kind,phrase,before,agent=terms[(j+sample)%len(terms)]
            value,wall,cpu=timed(lambda:search(reader,agent,phrase,before,detail));assert value==expected[kind],(detail,kind,value,expected[kind])
            if sample:timings[kind].append({'wall_ms':wall,'cpu_ms':cpu})
    row['rss_after_query_kib']=rss_kib();row['peak_after_query_kib']=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    reader.close();row['query_samples']=timings
    # 48 single-transaction writes of each kind. WAL sizes record bytes
    # generated with autocheckpoint disabled, not lifetime device writes.
    last_id=db.execute("SELECT id FROM messages WHERE agent='a' ORDER BY id DESC LIMIT 1").fetchone()[0]
    current=json.loads(db.execute('SELECT text FROM messages WHERE id=?',(last_id,)).fetchone()[0]);out=current['stdout']
    # Status-only changes keep normalized searchable body identical.
    def status(i):
        current['status']='running' if i%2==0 else 'succeeded';db.execute('UPDATE messages SET text=? WHERE id=?',(json.dumps(current,separators=(',',':')),last_id))
    # Same row repeatedly updated like published terminal output. Content
    # changes near the tail; each write indexes the whole current preview.
    def progress(i):
        current['stdout']=out+f'\nupdate marker {i:04}';db.execute('UPDATE messages SET text=? WHERE id=?',(json.dumps(current,separators=(',',':')),last_id))
    rng=random.Random(125)
    extra=[payload(count+i,repeated if shape=='repeated' else 'fixture output line 0000\n'+base64.b64encode(rng.randbytes(6700)).decode()) for i in range(48)]
    def append(i):db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('a','tool',?,?)",(extra[i],f'append-{i}'))
    for kind,func in [('status',status),('progress',progress),('append',append)]:
        db.execute('PRAGMA wal_checkpoint(TRUNCATE)');samples_w=[];samples_c=[]
        for i in range(48):
            _,w,c=timed(lambda:func(i));samples_w.append(w);samples_c.append(c)
        row[kind]={'median_ms':statistics.median(samples_w),'total_wall_ms':sum(samples_w),'total_cpu_ms':sum(samples_c),'wal_bytes':wal_size(path),'samples_ms':samples_w}
        db.execute('PRAGMA wal_checkpoint(TRUNCATE)')
    row['final_bytes']=size(path);row['freelist_pages']=db.execute('PRAGMA freelist_count').fetchone()[0]
    for _,phrase,before,agent in terms:
        assert search(db,agent,phrase,before,detail)==search(db,agent,phrase,before,'scan')
    row['rss_after_writes_kib']=rss_kib();row['peak_rss_kib']=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    db.close()
    summary={k:v for k,v in row.items() if k not in ('query_samples','status','progress','append')}
    summary['query_ms']={k:round(statistics.median(t['wall_ms'] for t in v),3) for k,v in timings.items()}
    summary['writes']={k:{'median_ms':round(row[k]['median_ms'],3),'wal_bytes':row[k]['wal_bytes']} for k in ('status','progress','append')}
    print(json.dumps(summary,ensure_ascii=False),flush=True)
    path.unlink()
    return row


def arm_process(pipe, args):
    try:
        pipe.send((True, benchmark_arm(*args)))
    except BaseException:
        pipe.send((False, traceback.format_exc()))
    finally:
        pipe.close()


def benchmark(folder,count,shape,details,samples,first_cohort=False):
    seedpath=folder/f'{shape}-{count}-seed.sqlite'; repeated=seed(seedpath,count,shape)
    terms=benchmark_terms(count,first_cohort)
    oracle=open_db(seedpath,True);expected={kind:search(oracle,agent,phrase,before) for kind,phrase,before,agent in terms};oracle.close()
    results=[]
    ctx=multiprocessing.get_context('spawn')
    for detail in details:
        parent,child=ctx.Pipe(duplex=False)
        worker=ctx.Process(target=arm_process,args=(child,(folder,seedpath,count,shape,detail,samples,repeated,expected,terms)))
        worker.start();child.close()
        try:
            ok,value=parent.recv()
        finally:
            parent.close();worker.join()
        assert worker.exitcode==0 and ok,value
        results.append(value)
    seedpath.unlink();return results



def main():
    p=argparse.ArgumentParser();p.add_argument('--output',type=Path,required=True);p.add_argument('--verify-only',action='store_true');p.add_argument('--counts',type=int,nargs='+',default=[500,5000]);p.add_argument('--shapes',nargs='+',choices=['repeated','entropy'],default=['repeated','entropy']);p.add_argument('--details',nargs='+',choices=['scan','none','full','signature','multi'],default=['scan','none','full']);p.add_argument('--samples',type=int,default=5);p.add_argument('--first-cohort',action='store_true');a=p.parse_args()
    with sqlite3.connect(':memory:') as c:
        metadata={'sqlite_version':sqlite3.sqlite_version,'source_id':c.execute('select sqlite_source_id()').fetchone()[0],'compile_options':[r[0] for r in c.execute('pragma compile_options')],'sql_sha256':hashlib.sha256(SQL.encode()).hexdigest(),'sql':SQL,'candidate_sql':INDEX_SQL,'signature_sql':SIGNATURE_SQL,'multi_sql':MULTI_SQL}
    print(json.dumps(metadata,ensure_ascii=False),flush=True)
    result={'metadata':metadata,'parity':[],'benchmarks':[]}
    with tempfile.TemporaryDirectory(prefix='ac-index-rnd-') as tmp:
        folder=Path(tmp)
        for detail in ('none','full','signature','multi') if os.environ.get('AC_SEARCH_SIGNATURE_EXTENSION') else ('none','full'):
            item=verify(detail,folder);print('PARITY',json.dumps(item),flush=True);result['parity'].append(item)
        if not a.verify_only:
            for count in a.counts:
                for shape in a.shapes:
                    result['benchmarks']+=benchmark(folder,count,shape,a.details,a.samples,a.first_cohort)
                    a.output.write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n')
    a.output.write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n')


if __name__=='__main__':main()
