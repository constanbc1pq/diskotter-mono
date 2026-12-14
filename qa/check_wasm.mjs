import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
import init, {inspect_file} from '../apps/web/dist/engine/diskotter_wasm.js'
const dir=process.argv[2]
const wasm=await init({module_or_path:fs.readFileSync(new URL('../apps/web/dist/engine/diskotter_wasm_bg.wasm',import.meta.url))})
const expected=JSON.parse(fs.readFileSync(path.join(dir,'native.json')))
const results={}
for(const [name,gold] of Object.entries(expected)){
    const f=fs.openSync(path.join(dir,name),'r')
    const len=fs.fstatSync(f).size
    const read=(p,n)=>{
        const off=Number(p)
        assert.ok(Number.isSafeInteger(off)&&off>=0&&off+n<=len&&n<=1048576)
        const b=new Uint8Array(n)
        assert.equal(fs.readSync(f,b,0,n,off),n)
        return b
    }
    const r=JSON.parse(inspect_file(String(len),read))
    fs.closeSync(f)
    assert.deepEqual(r,gold,name)
    results[name]=r
}
assert.equal(Object.keys(results).length,100)
fs.writeFileSync(path.join(dir,'wasm.json'),JSON.stringify(results))
console.log('100/100 identical, memory after checks',wasm.memory.buffer.byteLength)
