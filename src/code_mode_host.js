'use strict';
const vm = require('node:vm');
const readline = require('node:readline');
// Sent before accepting user code or assignment memory. This stays in the
// trusted outer process, never in the restricted cell VM.
process.stdout.write(JSON.stringify({type:'runtime_ready',node:process.versions.node,
    permission:typeof process.permission?.has==='function'})+'\n');
const input = readline.createInterface({input: process.stdin, crlfDelay: Infinity});
const context = vm.createContext(Object.create(null), {codeGeneration: {strings:false, wasm:false}});
let pump;
let busy = false;
let timer;

function bootstrap(start) {
    const queue = [], pending = new Map(), memory = new Map(Object.entries(start.memory));
    let sequence = 0;
    const publish = packet => queue.push(JSON.stringify(packet));
    const invoke = (name, args = {}) => new Promise((resolve,reject) => {
        const id = ++sequence;
        publish({type:'call', id, name, args});
        pending.set(id, {resolve,reject});
    });
    const tools = Object.create(null);
    for (const name of start.tools) {
        tools[name] = tools[name.slice('managed_'.length)] = args => invoke(name, args);
    }
    // The operation ID and explicit byte cursor survive any single HTTP wait.
    // Consume each page once in the application callback; never re-run the command.
    tools.wait_operation = async (initial, options = {}) => {
        let current = initial;
        const max = options.max_pages ?? 16;
        if (!Number.isInteger(max) || max < 1 || max > 64) throw new Error('max_pages must be 1..64');
        for (let i = 0; i < max; i++) {
            if (options.on_page) await options.on_page(current);
            if (!['wait','read_output'].includes(current.next_action)) return current;
            if (i + 1 === max) return current;
            current = await tools.get_operation({
                operation_id: current.operation_id,
                ...(current.next_output_cursor ? {output_cursor:current.next_output_cursor} : {}),
                yield_time_ms: current.next_action === 'read_output' ? 0 : (options.yield_time_ms ?? 10000),
                wait_until:'exit'
            });
        }
        return current;
    };
    const text = value => publish({type:'output',value:value === undefined ? null : value});
    const store = (key,value) => {
        if(typeof key !== 'string'||!key.length||value===undefined) throw new Error('store requires a key and JSON value');
        const copy=JSON.parse(JSON.stringify(value));
        publish({type:'store',key,value:copy});
        memory.set(key,copy);
    };
    Object.assign(globalThis, {
        tools:Object.freeze(tools), text, notify:text, store,
        load:key=>memory.has(key)?JSON.parse(JSON.stringify(memory.get(key))):undefined,
        console:Object.freeze({log:(...args)=>text(args.length===1?args[0]:args)}),
        yield_control:()=>invoke('$yield'), sleep:ms=>invoke('$sleep',{ms})
    });
    return {
        finish:value=>{if(value!==undefined)text(value);publish({type:'done'});},
        fail:error=>publish({type:'error',message:String(error?.message??error).slice(0,2000)}),
        pump:raw=>{
            if(raw){
                const result=JSON.parse(raw);
                const promise=pending.get(result.id);
                if(promise){
                    pending.delete(result.id);
                    if(result.error)promise.reject(new Error(result.error));else promise.resolve(result.value);
                }
            }
            return queue.splice(0).join('\n');
        }
    };
}

function flush() {
    if (busy) return;
    const packet = pump('');
    if (packet && !process.stdout.write(packet + '\n')) {
        busy=true;
        process.stdout.once('drain',()=>{busy=false;flush()});
    }
}
input.on('line',line=>{
    if(!pump){
        const start=JSON.parse(line);
        const code=start.code;
        delete start.code;
        const api=vm.runInContext('('+bootstrap.toString()+')('+JSON.stringify(start)+')',context);
        pump=api.pump;
        try{
            const script=new vm.Script('(async()=>{\n"use strict";\n'+code+'\n})()', {filename:'agent-chat-cell.js'});
            script.runInContext(context).then(api.finish).catch(api.fail);
        }catch(e){api.fail(e)}
        timer=setInterval(flush,5);
    }else{
        const packet=pump(line);
        if(packet)process.stdout.write(packet+'\n');
    }
});
input.on('close',()=>{clearInterval(timer); process.exit(0)});
