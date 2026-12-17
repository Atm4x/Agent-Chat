'use strict';
const vm = require('node:vm');
const readline = require('node:readline');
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
