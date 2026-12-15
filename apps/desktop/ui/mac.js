'use strict'
const macModes={
 apple:[tr('apple.title'),tr('apple.help'),tr('image.open')],
 logical:[tr('logical.title'),tr('logical.help'),tr('logical.choose')],
 anonymous:[tr('anonymous.title'),tr('anonymous.help'),tr('anonymous.choose')],
 research:[tr('research.title'),tr('research.help'),tr('research.choose')]
}
let macCancelled=false

const macRpc=(action,args={})=>invoke('mac_control',{request:{action,...args}})
let macCatalog=null,macLabel='',macSummary='',macWatch=null,macEpoch=null
const macView=()=>macCatalog?.views.find(v=>String(v.index)===el('mac-view').value)
function macTitle(v){
 return separated(v.format,['NTFS','FAT32','exFAT'].includes(v.format)?tr('mac.offsetName',v.offset):v.volume,
   term(v.kind),v.name,v.xid&&v.xid!=='0'?'XID '+v.xid:'')
}
function macRisks(v){
 return separated(tr('warning.'+v.kind),tr('mac.shared',v.shared),tr('mac.withheld',v.withheld),
   v.limited?tr('mac.partial'):'',...Object.entries(v.risks).map(([k,n])=>inline(term(k),' × ',n)))
}
function macSkipped(rows){
 const known={
    'Encrypted, system or unsupported APFS volume':'mac.skippedVolume',
    'Newest 16 checkpoints only':'mac.latest',
    'Allocation not proven · residual search disabled':'mac.noAllocation'
 }
 return joinText('\n',...rows.map(s=>{
    if(Object.hasOwn(known,s))return tr(known[s])
    const xid=s.match(/^(Unreadable snapshot|Checkpoint unavailable) · XID (\d+)$/)
    if(xid)return tr(xid[1]==='Unreadable snapshot'?'mac.snapshotRead':'mac.checkpointRead',xid[2])
    const part=s.match(/^Offset (\d+) · (.+)$/)
    return part?tr('mac.offset',part[1],term(part[2])):s
 }))
}
function macControls(lock){
 for(const item of document.querySelectorAll('#mac-panel button,#mac-panel ot-select,#mac-panel ot-check,#mac-panel input,#size-filter'))item.disabled=lock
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
 el('mac-drive').replaceChildren(localOption(tr('mac.refreshHint'),''))
 localText(el('mac-open'),tr(el('mac-image').checked?'mac.entire':'mac.open'))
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
 localText(el('mac-risk'),'')
}
const macFailure=e=>errorMessage(e,'mac.error.unknown','mac.error')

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
      localText(el('report'),'')
      localText(el('status'),tr('mac.removed'))
    }else if(next.arrivals!==prior.arrivals&&!current&&!busy){
      macEpoch=next
      localText(el('status'),tr('mac.arrival'))
    }
 },1200)
}
async function macList(){
 if(busy)return
 discard()
 macResetDrives()
 controls(true)
 localText(el('report'),'')
 localText(el('status'),tr('mac.checking'))
 try{
   const list=await macRpc('devices',{imaging:el('mac-image').checked})
   macEpoch=await macRpc('epoch')
   macObserve()
   if(!el('mac-image').checked)el('mac-drive').add(localOption(tr('local.startup'),'startup'))
   for(const item of list){
     const scope=item.scope==='disk'?tr('mac.sourceImage'):item.scope==='group'?tr('mac.eligible'):''
     el('mac-drive').add(localOption(separated(item.label,scope),item.id))
   }
   localText(el('status'),tr(el('mac-drive').options.length>1?'source.choose':'mac.empty'))
 }catch(e){localText(el('status'),macFailure(e))}
 finally{controls(false)}
}
function macFolders(){
 const v=macView(),dir=el('mac-dir'),q=el('mac-query').value.trim().toLowerCase()
 if(!v)return
 dir.replaceChildren()
 if(!macCatalog.pinned)dir.add(localOption(tr(q?'mac.match':'mac.pick'),''))
 if(!q&&!macCatalog.pinned)dir.add(localOption(tr('mac.all'),'all'))
 const list=v.folders.filter(f=>f.path.toLowerCase().includes(q))
 for(const f of list.slice(0,1000))dir.add(OtterUI.option(f.path,String(f.index)))
 if(list.length>1000)dir.add(localOption(tr('mac.truncated'),''))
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
 localText(el('mac-risk'),macRisks(v))

 macFolders()
}
async function macTask(task){
 if(busy)return
 macCancelled=false
 let timer
 controls(true)
 el('progress').hidden=false
 el('progress').removeAttribute('value')
 try{
    timer=setInterval(async()=>{
      const t=current
      if(!t)return
      const n=await invoke('progress',{id:t.id}).catch(()=>null)
      if(n&&current===t&&busy)localText(el('status'),tr('mac.read',localNumber(Number(n)/1048576,1)))
    },600)
    await task()
 }catch(e){
   if(!macCancelled){
     discard()
     localText(el('status'),macFailure(e))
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
   localText(el('report'),'')
   localText(el('status'),tr('source.choose'))
   const t=device||finder?await macRpc('open',{id,imaging,finder}):kind==='logical'?await macRpc('logical'):await invoke('choose',{mode:kind})
   if(!t){localText(el('status'),tr('ready'));return}
   if(t.history){showHistory(t);return}
   current=t
   controls(true)
   el('source').hidden=false
   localText(el('source'),tr('source.size',device||finder?t.source_label:tr(kind==='logical'?'mac.logical':'mac.imageLabel'),localNumber(t.length)))
   el('mac-devices').hidden=true
   if(device||finder||kind==='logical'){
      macEpoch=await macRpc('epoch')
      if(current!==t)return
      macObserve()
   }
   if(imaging){
     localText(el('status'),tr('mac.chooseTarget'))
     const result=await invoke('image_disk',{id:t.id})
     if(current!==t)return
     discard()
     localText(el('report'),imageReceipt(result))
     localText(el('status'),tr(result?'image.verified':'image.cancelled'))
     return
   }
   if(kind==='logical'||kind==='anonymous')return macScan(t,false)
   return macBrowse(t)
 })
}
async function macBrowse(t){
   localText(el('status'),tr('mac.indexing'))
   const catalog=await macRpc('views',{id:t.id})
   if(current!==t)return
   if(!catalog.views.length){
     discard()
     localText(el('status'),tr('mac.noViews'))
     localText(el('report'),macSkipped(catalog.skipped))
     return
   }
   macCatalog=catalog
   for(const v of catalog.views)el('mac-view').add(localOption(macTitle(v),String(v.index)))
   const prior=catalog.views.find(v=>v.kind==='snapshot')||catalog.views.find(v=>v.kind==='residual')
   if(prior)el('mac-view').value=String(prior.index)
   el('mac-scope').hidden=false
   localText(el('status'),tr('mac.version'))
   localText(el('report'),macSkipped(catalog.skipped))
   macChooseView()
}
async function macScan(t,scoped){
 const v=scoped?macView():null
 const dir=el('mac-dir')
 if(scoped&&(!v||!dir.value))return
 const folder=!v||dir.value==='all'?null:Number(dir.value)
 const recursive=mode==='logical'?el('mac-deep').checked:folder!==null&&el('mac-recursive').checked
 const formatted=!!v&&el('mac-format').checked
 macLabel=v?separated(macTitle(v),formatted?tr('nav.formatted'):''):macModes[mode][0]
 const folderLabel=v?(folder===null?tr('mac.all'):dir.selectedOption.textContent):''
 macSummary=separated(macLabel,folderLabel,
   folder!==null||mode==='logical'?tr(recursive?'scope.recursive':'mac.direct'):'',
   v?macRisks(v):'')

 el('mac-scope').hidden=true
 localText(el('status'),tr('mac.scanning'))
 const result=await macRpc('scan',{id:t.id,view:v?.index??null,folder,recursive,formatted})
 if(t!==current)return
 renderSearch(result)
 el('mac-change').hidden=!v
 if(!result.layouts.length)localText(el('report'),macSummary)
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
   localText(el('report'),macSkipped(macCatalog.skipped))
   localText(el('status'),tr('mac.version'))
 })
}
function initMac(){
 if(!prefs.mac)return
 Object.assign(modes,macModes)
 el('mac-nav').hidden=false
 el('mac-list').onclick=macList
 el('mac-drive').onchange=macScope
 el('mac-image').onchange=macResetDrives
 el('mac-open').onclick=()=>el('mac-drive').value==='startup'?openHistory('startup'):macOpen('drive')
 el('mac-view').onchange=macChooseView
 el('mac-dir').onchange=macScope
 el('mac-query').oninput=macFolders
 el('mac-search').onclick=()=>macTask(()=>macScan(current,true))
 el('mac-change').onclick=macReselect
 el('mac-close').onclick=()=>select(mode)
 for(const [id,action] of [['check','status'],['install','register'],['remove','revoke']]){
   el('mac-'+id).onclick=()=>macTask(async()=>{
      const n=await macRpc(action)
      const keys={'-1':'mac.readonly','-2':'mac.rejected','0':'mac.unregistered','1':'mac.enabled','2':'mac.approval','3':'mac.notFound'}
      localText(el('mac-service'),tr(keys[n]||'mac.unavailable'))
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
 refresh(true)
 await preview(0)
 const initial=uiLanguage.current()
 const path=files()[0].path
 const digest=files()[0].sha256
 const view=el('mac-view').value,folder=el('mac-dir').value
 for(const lang of ['zh-CN','en',initial]){
   // Exercise native language IPC without persisting a test preference.
   await uiLanguage.change(lang,false)
   const zh=lang==='zh-CN'
   if(document.documentElement.lang!==lang||current.id!==before||!picked.has(0)||
      !el('rows').querySelector('ot-check')?.checked||el('mac-view').value!==view||
      el('mac-dir').value!==folder||!el('mac-recursive').checked||
      !el('preview').textContent.includes(digest)||!el('rows').textContent.includes(path)||
      !el('report').textContent.includes(zh?'历史残留记录':'Residual records')||
      !el('preview').textContent.includes(zh?'十六进制文件头':'Hex header'))return false
 }
 await macReselect()
 if(current.id===before||search||picked.size)return false
 el('mac-recursive').checked=false
 await macTask(()=>macScan(current,true))
 return !!search&&files().length===1&&files()[0].name==='one.txt'
}
