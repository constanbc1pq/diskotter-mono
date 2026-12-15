'use strict'
const macModes={
 apple:['Recover from a Mac drive','Choose a folder, refresh external drives or open a raw image. Read the folder tree first, then select a version. Use an independent target disk.','Open disk image'],
 logical:['Read an authorized copy','Choose a local backup, mounted history folder or unlocked plaintext folder. Copies existing files only. No raw startup disk access or cloud downloads.','Choose backup folder'],
 anonymous:['Deep search · image only','Search the first 128 MiB of one unencrypted APFS volume for contiguous JPEG and MP4 data in free space. File names and folders are unknown. Review every hit.','Search the image for anonymous content'],
 research:['Lost APFS volumes · research','Use a controlled image only. Search the first 512 MiB for surviving containers after a lost partition table, erased disk or deleted volume. Old checkpoints can be incomplete. No partition changes.','Find surviving containers']
}
const macRpc=(action,args={})=>invoke('mac_control',{request:{action,...args}})
let macCatalog=null,macLabel='',macSummary='',macWatch=null,macEpoch=null
const macView=()=>macCatalog?.views.find(v=>String(v.index)===el('mac-view').value)
const macTitle=v=>[v.format,v.volume||'@ '+v.offset,v.kind,v.name,v.xid&&v.xid!=='0'?'XID '+v.xid:''].filter(Boolean).join(' · ')
function macControls(lock){
 for(const item of document.querySelectorAll('#mac-panel button,#mac-panel select,#mac-panel input,#size-filter'))item.disabled=lock
 el('mac-open').disabled=lock||!el('mac-drive').value
 el('mac-search').disabled=lock||!macView()||!el('mac-dir').value
 el('mac-recursive').disabled=lock||el('mac-dir').value==='all'
 el('mac-close').hidden=!current||!macModes[mode]
}
function macSelect(key){
 el('mac-panel').hidden=el('mac-help').hidden=!macModes[key]
 el('mac-devices').hidden=key!=='apple'
 el('mac-copy').hidden=key!=='logical'
 el('mac-recursive').checked=el('mac-deep').checked=true
 el('mac-image').checked=false
 macResetDrives()
}
function macResetDrives(){
 el('mac-drive').replaceChildren(new Option('Refresh to find eligible external drives',''))
 el('mac-open').textContent=el('mac-image').checked?'Image entire disk':'Read volumes'
 el('mac-open').disabled=true
}
function macDiscard(){
 clearInterval(macWatch)
 macWatch=macEpoch=macCatalog=null
 macSummary=macLabel=''
 for(const id of ['mac-dir','mac-view'])el(id).replaceChildren()
 el('mac-scope').hidden=el('mac-change').hidden=el('mac-close').hidden=true
 el('mac-devices').hidden=mode!=='apple'
 el('mac-query').value=''
 el('mac-risk').textContent=''
}
function macFailure(e){
 return accessErrors[e]||({
   mac_permission:'Access denied. Use a readable image or the authorized signed service. Do not disable system protection.',
   mac_placeholder:'Choose a local folder. Links and cloud placeholders are excluded.',
   mac_system:'Only a supported external folder is eligible. For startup disks, use Backup copies.',
   directory_changed:'No matching folder identity in these versions. Choose an existing parent or open a different historical tree.',
   mac_unsupported:'Unsupported or inconsistent metadata. Check for encryption, shared storage or an incomplete image.',
   mac_no_files:'No eligible local files. Check access and cloud status.',
   invalid_scope:'Select a folder below the volume root or explicitly choose the whole volume.',
   read_error:'Read failed. Stop if the drive is unstable.',
   raw_image_required:'Choose a sector-aligned IMG, RAW or DD image.'
 })[e]||'Cannot verify this source. Close the task and try a stable copy.'
}
function macObserve(){
 clearInterval(macWatch)
 macWatch=setInterval(async()=>{
    const prior=macEpoch
    if(!prior)return
    const next=await macRpc('epoch').catch(()=>null)
    if(prior!==macEpoch)return
    if(!next||next.epoch!==prior.epoch){
      discard()
      macResetDrives()
      el('report').textContent=''
      el('status').textContent='Device change or sleep detected. Refresh and authorize again.'
    }else if(next.arrivals!==prior.arrivals&&!current&&!busy){
      macEpoch=next
      el('status').textContent='New device detected. Refresh to list it.'
    }
 },1200)
}
async function macList(){
 if(busy)return
 discard()
 macResetDrives()
 controls(true)
 el('report').textContent=''
 el('status').textContent='Checking external media…'
 try{
   const list=await macRpc('devices',{imaging:el('mac-image').checked})
   macEpoch=await macRpc('epoch')
   macObserve()
   for(const item of list)el('mac-drive').add(new Option(item.label,item.id))
   el('status').textContent=list.length?'Choose a source':'No eligible drive. Try an image or a readable backup.'
 }catch(e){el('status').textContent=macFailure(e)}
 finally{controls(false)}
}
function macFolders(){
 const v=macView(),dir=el('mac-dir'),q=el('mac-query').value.trim().toLowerCase()
 if(!v)return
 dir.replaceChildren()
 if(!macCatalog.pinned)dir.add(new Option(q?'Select a matching folder':'Choose a folder or whole volume',''))
 if(!q&&!macCatalog.pinned)dir.add(new Option('Entire selected volume · 全卷','all'))
 const list=v.folders.filter(f=>f.path.toLowerCase().includes(q))
 for(const f of list.slice(0,1000))dir.add(new Option(f.path,String(f.index)))
 if(list.length>1000)dir.add(new Option('First 1,000 folders · narrow the search',''))
 el('mac-query').hidden=macCatalog.pinned
 macScope()
}
function macScope(){
 const v=macView()
 el('mac-format').checked=false
 el('mac-quick').hidden=v?.format!=='NTFS'||el('mac-dir').value!=='all'
 macControls(busy)
}
function macChooseView(){
 const v=macView()
 if(!v)return
 el('mac-query').value=''
 const warnings={current:'Existing files. Select a snapshot or residual view for older files.',snapshot:'Existing snapshot. Changes are compared with the current tree.',deleted:'Check names and content before saving.',residual:'No snapshot required. Surviving bytes may have changed or been trimmed.',erased_container:'Recovered checkpoint after a cleared header. Allocation and data may be stale.',partition:'Surviving container. Original partition identity is unverified.',erased:'Retired volume. Data may be missing or overwritten.'}
 el('mac-risk').textContent=[warnings[v.kind],v.shared+' shared',v.withheld+' withheld',v.limited?'Partial index':'',...Object.entries(v.risks).map(([k,n])=>k.replaceAll('_',' ')+' × '+n)].filter(Boolean).join(' · ')
 macFolders()
}
async function macTask(task){
 if(busy)return
 let timer
 controls(true)
 el('progress').hidden=false
 el('progress').removeAttribute('value')
 try{
    timer=setInterval(async()=>{
      const t=current
      if(!t)return
      const n=await invoke('progress',{id:t.id}).catch(()=>null)
      if(n&&current===t&&busy)el('status').textContent='Read '+(Number(n)/1048576).toFixed(1)+' MiB'
    },600)
    await task()
 }catch(e){
   if(current||!el('status').textContent.startsWith('Cancelled')){
     discard()
     el('status').textContent=macFailure(e)
   }
 }finally{
   clearInterval(timer)
   el('progress').hidden=true
   controls(false)
 }
}
async function macOpen(kind){
 return macTask(async()=>{
   const device=kind==='drive',finder=kind==='finder',imaging=device&&el('mac-image').checked
   const id=device?el('mac-drive').value:''
   discard()
   macResetDrives()
   el('report').textContent=''
   el('status').textContent='Choose a source'
   const t=device||finder?await macRpc('open',{id,imaging,finder}):kind==='logical'?await macRpc('logical'):await invoke('choose',{mode:kind})
   if(!t){el('status').textContent='Ready';return}
   current=t
   controls(true)
   el('source').hidden=false
   el('source').textContent=t.source_label+' · '+Number(t.length).toLocaleString()+' bytes'
   el('mac-devices').hidden=true
   if(device||finder||kind==='logical'){
      macEpoch=await macRpc('epoch')
      if(current!==t)return
      macObserve()
   }
   if(imaging){
     el('status').textContent='Choose another physical disk. Reselect the same folder to resume.'
     const result=await invoke('image_disk',{id:t.id})
     if(current!==t)return
     discard()
     el('report').textContent=result||''
     el('status').textContent=result?'Image verified':'Imaging cancelled'
     return
   }
   if(kind==='logical'||kind==='anonymous')return macScan(t,false)
   el('status').textContent='Reading volume metadata…'
   const catalog=await macRpc('views',{id:t.id})
   if(current!==t)return
   if(!catalog.views.length){
     discard()
     el('status').textContent='No readable versions. Check for encryption or damaged metadata.'
     el('report').textContent=catalog.skipped.join('\n')
     return
   }
   macCatalog=catalog
   for(const v of catalog.views)el('mac-view').add(new Option(macTitle(v),String(v.index)))
   const prior=catalog.views.find(v=>v.kind==='snapshot')||catalog.views.find(v=>v.kind==='residual')
   if(prior)el('mac-view').value=String(prior.index)
   el('mac-scope').hidden=false
   el('status').textContent='Choose a version and scope'
   el('report').textContent=catalog.skipped.join('\n')
   macChooseView()
 })
}
async function macScan(t,scoped){
 const v=scoped?macView():null
 const dir=el('mac-dir')
 if(scoped&&(!v||!dir.value))return
 const folder=!v||dir.value==='all'?null:Number(dir.value)
 const recursive=mode==='logical'?el('mac-deep').checked:folder!==null&&el('mac-recursive').checked
 const formatted=!!v&&el('mac-format').checked
 macLabel=v?macTitle(v)+(formatted?' · Quick format':''):macModes[mode][0]
 macSummary=[macLabel,v?dir.selectedOptions[0].text:'',folder!==null||mode==='logical'?recursive?'Including subfolders':'Direct files only':'',v?el('mac-risk').textContent:''].filter(Boolean).join(' · ')
 el('mac-scope').hidden=true
 el('status').textContent='Checking selected content…'
 const result=await macRpc('scan',{id:t.id,view:v?.index??null,folder,recursive,formatted})
 if(t!==current)return
 renderSearch(result)
 el('mac-change').hidden=!v
 if(!result.layouts.length)el('report').textContent=macSummary
}
async function macReselect(){
 return macTask(async()=>{
   const t=current
   clearResults()
   const id=await macRpc('reselect',{id:t.id})
   if(t!==current){await invoke('close_job',{id}).catch(()=>{});return}
   current={...t,id}
   el('mac-scope').hidden=false
   el('mac-change').hidden=true
   el('report').textContent=macCatalog.skipped.join('\n')
   el('status').textContent='Choose a version and scope'
 })
}
function initMac(){
 if(!prefs.mac)return
 Object.assign(modes,macModes)
 el('mac-nav').hidden=false
 el('mac-list').onclick=macList
 el('mac-drive').onchange=macScope
 el('mac-image').onchange=macResetDrives
 el('mac-open').onclick=()=>macOpen('drive')
 el('mac-finder').onclick=()=>macOpen('finder')
 el('mac-view').onchange=macChooseView
 el('mac-dir').onchange=macScope
 el('mac-query').oninput=macFolders
 el('mac-search').onclick=()=>macTask(()=>macScan(current,true))
 el('mac-change').onclick=macReselect
 el('mac-close').onclick=()=>select(mode)
 for(const [id,action] of [['check','status'],['install','register'],['remove','revoke']]){
   el('mac-'+id).onclick=()=>macTask(async()=>{
      const n=await macRpc(action)
      el('mac-service').textContent=({'-1':'No configured signing team. Only existing read privileges are available.','-2':'Request failed. Check System Settings.','0':'Unregistered','1':'Enabled','2':'Approval required in System Settings','3':'Service missing'})[n]||'Unavailable'
   })
 }
}
async function macSmoke(){
 select('apple')
 await macOpen('apple')
 if(!macCatalog)return false
 const v=macCatalog.views.find(v=>v.kind==='residual')
 if(!v)return false
 el('mac-view').value=String(v.index)
 macChooseView()
 el('mac-dir').value=String(v.folders.find(d=>d.path==='Photos').index)
 macScope()
 await macTask(()=>macScan(current,true))
 if(!search||files().length!==3)return false
 const before=current.id
 picked.add(0)
 await macReselect()
 if(current.id===before||search||picked.size)return false
 el('mac-recursive').checked=false
 await macTask(()=>macScan(current,true))
 return !!search&&files().length===1&&files()[0].name==='one.txt'
}
