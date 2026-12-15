'use strict'
const get=id=>document.getElementById(id)
let session
get('consent').onchange=()=>{
  if(!get('consent').checked)session=null
  get('export').disabled=!get('consent').checked||!globalThis.crypto?.randomUUID
}
for(const id of ['intent','channel'])get(id).onchange=()=>{session=null}
get('export').onclick=()=>{
  if(!get('consent').checked)return
  session??=crypto.randomUUID()
  const data={consent:true,session,intent:get('intent').value,channel:get('channel').value,
    stage:get('stage').value,market:'unknown',language:document.documentElement.lang,version:desktopVersion}
  const a=document.createElement('a')
  a.href=URL.createObjectURL(new Blob([JSON.stringify(data)+'\n'],{type:'application/x-ndjson'}))
  a.download='DiskOtter-feedback.jsonl'
  a.click()
  setTimeout(()=>URL.revokeObjectURL(a.href),30000)
}
