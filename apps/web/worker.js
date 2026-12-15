// Inserted after wasm-bindgen in a dedicated, network-disabled Worker.
self.onmessage = async ({data: file}) => {
  try {
    const wasm = Uint8Array.from(atob(WASM_BYTES), c => c.charCodeAt(0))
    await wasm_bindgen({module_or_path: wasm})
    if(file.action==='remux'){
      if(!(file.src instanceof ArrayBuffer)||file.src.byteLength>33554432)throw Error('budget')
      const data=wasm_bindgen.fast_start(new Uint8Array(file.src))
      self.postMessage({copy:data},[data.buffer])
      return
    }
    let total=0,last=0
    const reader=typeof FileReaderSync==='function'?new FileReaderSync():null
    const progress=n=>{
      total+=n
      if(!last||total-last>=1048576){
        self.postMessage({progress:total})
        last=total
      }
    }
    // Some local WebKit origins cannot dereference a Blob inside the worker.
    // Only switch on the first read. Re-run the deterministic parser from a
    // bounded cache, requesting each missing byte window once from the UI.
    const cache=new Map()
    let direct=!!reader
    for(let attempt=0;attempt<=256;attempt++){
      let missing=null
      const report=wasm_bindgen.inspect_file(String(file.size),(position,n)=>{
        const off=Number(position)
        const key=position+'-'+n
        if(cache.has(key))return cache.get(key)
        if(!Number.isSafeInteger(off)||off<0||off+n>file.size||n>1048576||
            total+n>67108864||missing)throw Error('range')
        if(direct){
          try{
            const part=new Uint8Array(reader.readAsArrayBuffer(file.slice(off,off+n)))
            if(part.length!==n)throw Error('short')
            progress(part.length)
            return part
          }catch(e){
            if(total)throw e
            direct=false
          }
        }
        missing={off,n,key}
        return null
      })
      if(!missing){
        self.postMessage({report:JSON.parse(report)})
        return
      }
      if(attempt===256)throw Error('replay limit')
      const {off,n,key}=missing
      const response=await new Promise(resolve=>{
        self.onmessage=e=>resolve(e.data)
        self.postMessage({range:{off,n}})
      })
      if(!(response instanceof ArrayBuffer)||response.byteLength!==n){
        self.postMessage({report:JSON.parse(report)})
        return
      }
      cache.set(key,new Uint8Array(response))
      progress(n)
    }
  } catch {self.postMessage({failed:true})}
}
