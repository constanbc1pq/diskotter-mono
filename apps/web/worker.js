// Inserted after the wasm-bindgen module in a dedicated, network-disabled Worker.
self.onmessage = async ({data: file}) => {
  try {
    const wasm = Uint8Array.from(atob(WASM_BYTES), c => c.charCodeAt(0))
    await wasm_bindgen({module_or_path: wasm})
    const reader = new FileReaderSync()
    let total=0, last=0
    const report=wasm_bindgen.inspect_file(String(file.size), (position,n)=>{
      const off=Number(position)
      if (!Number.isSafeInteger(off) || off<0 || off+n>file.size ||
          n>1048576 || total+n>67108864) throw Error('range')
      const part = new Uint8Array(reader.readAsArrayBuffer(file.slice(off,off+n)))
      total+=part.length
      if(!last || total-last>=1048576) {
        self.postMessage({progress:total})
        last=total
      }
      return part
    })
    self.postMessage({report:JSON.parse(report)})
  } catch {self.postMessage({failed:true})}
}
