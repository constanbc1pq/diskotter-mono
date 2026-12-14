import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import init,{fast_start} from '../apps/web/dist/engine/diskotter_wasm.js'
await init({module_or_path:fs.readFileSync(new URL('../apps/web/dist/engine/diskotter_wasm_bg.wasm',import.meta.url))})
const input=process.argv[2]
const work=fs.mkdtempSync(path.join(process.argv[3],'remux-'))
const packets=p=>JSON.parse(execFileSync('ffprobe',['-v','error','-show_packets','-show_data_hash','sha256','-show_entries','packet=stream_index,pts,dts,duration,size,data_hash','-of','json',p])).packets
try{
 for(let i=0;i<20;i++){
   const src=path.join(input,'normal-'+String(2*i).padStart(2,'0')+'.mp4')
   const copy=fast_start(fs.readFileSync(src))
   const out=path.join(work,'test.mp4')
   fs.writeFileSync(out,copy)
   assert.deepEqual(packets(src),packets(out))
   assert.throws(()=>fast_start(fs.readFileSync(path.join(input,'truncated-'+String(i).padStart(2,'0')+'.mp4'))))
 }
 console.log('WASM: all packets and timestamps match for 20 files. Rejected 20 truncated inputs.')
}finally{fs.rmSync(work,{recursive:true,force:true})}
