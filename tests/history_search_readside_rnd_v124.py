#!/usr/bin/env python3
"""Read-side-only signature cache feasibility, no production schema changes.

Uses the same disposable messages schema and bundled release SQLite as the
index R&D. The revision fixtures reproduce the existing history invalidation
contract for message insert/update/delete; not the full Store's dependent rows.
"""
import argparse
import json
import multiprocessing
import traceback
from pathlib import Path
import sqlite3
import statistics
import tempfile
import time
from history_search_index_rnd_v124 import (BODY, MAX_ID, benchmark_terms, open_db,
    rss_kib, search, seed, size, timed, wal_size)

REVISION_SCHEMA = '''CREATE TABLE history_versions(agent TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
 epoch BLOB NOT NULL DEFAULT(randomblob(16)), revision INTEGER NOT NULL DEFAULT 0, reset_revision INTEGER NOT NULL DEFAULT 0);
CREATE TABLE history_changed_rows(message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 agent TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE, revision INTEGER NOT NULL);
CREATE INDEX history_changed_by_revision ON history_changed_rows(agent,revision);
INSERT INTO history_versions(agent) SELECT id FROM agents;
CREATE TRIGGER history_agent_insert AFTER INSERT ON agents BEGIN INSERT INTO history_versions(agent) VALUES(NEW.id); END;
CREATE TRIGGER history_message_delete BEFORE DELETE ON messages BEGIN UPDATE history_versions SET revision=revision+1,reset_revision=revision+1 WHERE agent=OLD.agent; END;
CREATE TRIGGER history_message_rekey AFTER UPDATE OF id,agent,role ON messages WHEN OLD.id IS NOT NEW.id OR OLD.agent IS NOT NEW.agent OR OLD.role IS NOT NEW.role BEGIN
 UPDATE history_versions SET revision=revision+1,reset_revision=revision+1 WHERE agent IN(OLD.agent,NEW.agent); END;'''
TOUCH = '''UPDATE history_versions SET revision=revision+1 WHERE agent=(SELECT agent FROM messages WHERE id=NEW.id);
 INSERT INTO history_changed_rows(message_id,agent,revision) SELECT m.id,m.agent,v.revision FROM messages m JOIN history_versions v ON v.agent=m.agent WHERE m.id=NEW.id
 ON CONFLICT(message_id) DO UPDATE SET agent=excluded.agent,revision=excluded.revision;'''


def init_revision(db):
    db.executescript(REVISION_SCHEMA + f'CREATE TRIGGER history_message_insert AFTER INSERT ON messages BEGIN {TOUCH} END;' +
                    f'CREATE TRIGGER history_message_update AFTER UPDATE OF text ON messages WHEN OLD.text IS NOT NEW.text BEGIN {TOUCH} END;')


class Cache:
    def __init__(self, path):
        self.reader = open_db(path, True)
        self.reader.execute('PRAGMA query_only=OFF')
        self.reader.execute('PRAGMA temp_store=MEMORY')
        self.reader.execute('CREATE TEMP TABLE ac_search_sig(id INTEGER PRIMARY KEY,agent TEXT NOT NULL,bits BLOB NOT NULL)')
        self.reader.execute('CREATE INDEX temp.ac_search_sig_agent_id ON ac_search_sig(agent,id)')
        # Even with query_only temporarily disabled, the main database handle
        # was opened mode=ro; an actual write to it must fail.
        try:
            self.reader.execute('UPDATE main.messages SET text=text WHERE id=1')
        except sqlite3.OperationalError as e:
            assert 'readonly' in str(e), e
        else:
            raise AssertionError('main database write was admitted')
        self.reader.execute('PRAGMA query_only=ON')
        self.scope = None

    def run(self, agent, terms, expected_scope=None, fail=False, cancel=False):
        db=self.reader
        db.execute('PRAGMA query_only=OFF')
        db.execute('BEGIN')
        try:
            row=db.execute('SELECT epoch,reset_revision,revision FROM main.history_versions WHERE agent=?',(agent,)).fetchone()
            if row is None: raise ValueError('missing chat')
            epoch,reset,revision=row
            if expected_scope is not None and (epoch,reset) != expected_scope:
                raise ValueError('stale scope')
            before=self.scope
            if cancel:
                db.set_progress_handler(lambda:1,1000)
            start=time.perf_counter_ns()
            if before is None or before[:3] != (agent,epoch,reset):
                db.execute('DELETE FROM temp.ac_search_sig')
                db.execute(f'INSERT INTO temp.ac_search_sig SELECT id,agent,ac_multi_signature(lower({BODY})) FROM main.messages WHERE agent=?',(agent,))
                mode='build'
            elif before[3]!=revision:
                assert revision>=before[3]
                db.execute(f'''INSERT INTO temp.ac_search_sig(id,agent,bits)
                    SELECT m.id,m.agent,ac_multi_signature(lower({BODY})) FROM main.history_changed_rows c
                    JOIN main.messages m ON m.id=c.message_id WHERE c.agent=? AND m.agent=? AND c.revision>? AND c.revision<=?
                    ON CONFLICT(id) DO UPDATE SET agent=excluded.agent,bits=excluded.bits''',(agent,agent,before[3],revision))
                mode='delta'
            else: mode='unchanged'
            refresh_ms=(time.perf_counter_ns()-start)/1e6
            count=db.execute('SELECT count(*) FROM temp.ac_search_sig').fetchone()[0]
            if fail: raise RuntimeError('simulated before commit failure')
            # Exact same content snapshot for signatures and result.
            samples=[]
            for term,cursor in terms:
                result,wall,cpu=timed(lambda:search(db,agent,term,cursor,'multi'))
                assert result==search(db,agent,term,cursor,'scan'),(term,result)
                samples.append({'term':term,'wall_ms':wall,'cpu_ms':cpu})
            db.execute('COMMIT')
            self.scope=(agent,epoch,reset,revision)
            return {'mode':mode,'refresh_ms':refresh_ms,'count':count,'samples':samples}
        except BaseException:
            db.set_progress_handler(None,0)
            if db.in_transaction: db.execute('ROLLBACK')
            raise
        finally:
            db.set_progress_handler(None,0)
            db.execute('PRAGMA query_only=ON')

    def close(self): self.reader.close()


def fixture(folder,count,shape):
    path=folder/f'{shape}-{count}.sqlite';seed(path,count,shape)
    writer=open_db(path);init_revision(writer);writer.execute('PRAGMA wal_checkpoint(TRUNCATE)')
    main_before=size(path);wal_before=wal_size(path);rss0=rss_kib();cache=Cache(path)
    terms=[(term,cursor) for _,term,cursor,agent in benchmark_terms(count) if agent=='a']
    try: cache.run('a',terms,cancel=True)
    except sqlite3.OperationalError as e: assert 'interrupted' in str(e),e
    else: raise AssertionError('build cancellation did not interrupt SQL')
    assert cache.scope is None and cache.reader.execute('SELECT count(*) FROM temp.ac_search_sig').fetchone()[0]==0
    first=cache.run('a',terms)
    assert first['count']==count and first['mode']=='build';assert size(path)==main_before and wal_size(path)==wal_before
    rss1=rss_kib()
    second=cache.run('a',terms);assert second['mode']=='unchanged'
    old_scope=cache.scope[1:3]
    last=writer.execute("SELECT id,text FROM messages WHERE agent='a' ORDER BY id DESC LIMIT 1").fetchone()
    payload=json.loads(last[1]);payload['stdout']+='\nnew unique readside marker'
    writer.execute('BEGIN IMMEDIATE');writer.execute('UPDATE messages SET text=? WHERE id=?',(json.dumps(payload,separators=(',',':')),last[0]))
    uncommitted=cache.run('a',[('new unique readside marker',MAX_ID)]);assert uncommitted['mode']=='unchanged'
    writer.execute('COMMIT')
    # Force rollback of an in-progress temp update; the published cursor must
    # remain old and the next request must recover from the same dirty row.
    old=cache.scope
    try: cache.run('a',[('new unique readside marker',MAX_ID)],fail=True)
    except RuntimeError as e: assert str(e)=='simulated before commit failure'
    else: raise AssertionError('rollback was not executed')
    assert cache.scope==old
    before_delta=(size(path),wal_size(path))
    delta=cache.run('a',[('new unique readside marker',MAX_ID)]);assert delta['mode']=='delta'
    assert (size(path),wal_size(path))==before_delta
    writer.execute("INSERT INTO messages(agent,role,text,request_id) VALUES('a','agent','new append marker','readside')")
    append=cache.run('a',[('new append marker',MAX_ID)]);assert append['mode']=='delta' and append['count']==count+1
    writer.execute('DELETE FROM messages WHERE id=?',(last[0],))
    try:cache.run('a',terms[:1],old_scope)
    except ValueError as e:assert str(e)=='stale scope'
    else:raise AssertionError('stale reset scope admitted')
    reset=cache.run('a',[('new unique readside marker',MAX_ID)]);assert reset['mode']=='build' and reset['count']==count
    switch=cache.run('b',[('fixture output line 0000',MAX_ID)]);assert switch['mode']=='build'
    writer.execute('BEGIN');writer.execute("DELETE FROM messages WHERE agent='b'");writer.execute("DELETE FROM agents WHERE id='b'");writer.execute("INSERT INTO agents(id,name,resume) VALUES('b','B again','fixture')");writer.execute('COMMIT')
    recreate=cache.run('b',[('fixture output line 0000',MAX_ID)]);assert recreate['mode']=='build' and recreate['count']==0
    cache.close();writer.close();path.unlink()
    return {'count':count,'shape':shape,'first':first,'second':second,'uncommitted':uncommitted,'delta':delta,'append':append,'reset':reset,'switch':switch,'recreate':recreate,'rss_before_kib':rss0,'rss_after_build_kib':rss1,'no_main_write_on_build':True,'rollback_cursor':True,'stale_scope_rejected':True,'cancelled_build':True}


def isolated_fixture(pipe, args):
    try: pipe.send((True,fixture(*args)))
    except BaseException: pipe.send((False,traceback.format_exc()))
    finally: pipe.close()


def main():
    p=argparse.ArgumentParser();p.add_argument('--output',type=Path,required=True);p.add_argument('--counts',nargs='+',type=int,default=[5000]);args=p.parse_args();rows=[]
    with tempfile.TemporaryDirectory(prefix='ac-readside-rnd-') as name:
        folder=Path(name)
        for count in args.counts:
            for shape in ('repeated','entropy'):
                ctx=multiprocessing.get_context('spawn');parent,child=ctx.Pipe(duplex=False)
                worker=ctx.Process(target=isolated_fixture,args=(child,(folder,count,shape)));worker.start();child.close()
                try: ok,row=parent.recv()
                finally: parent.close();worker.join()
                assert worker.exitcode==0 and ok,row
                rows.append(row);args.output.write_text(json.dumps(rows,indent=2)+'\n')
                print(json.dumps({k:v if k not in ('first','second','uncommitted','delta','append','reset','switch','recreate') else {x:y for x,y in v.items() if x!='samples'} for k,v in row.items()}),flush=True)


if __name__=='__main__':main()
