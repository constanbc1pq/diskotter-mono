'use strict'
const invoke=window.__TAURI__.core.invoke
const modes={
 fragments:[tr('fragments.title'),tr('fragments.help')],
 folder:[tr('nav.folder'),tr('folder.help')],
 video:[tr('video.title'),tr('video.help')],
 card:[tr('card.title'),tr('card.help')],
 deleted:[tr('deleted.title'),tr('deleted.help')],
 formatted:[tr('formatted.title'),tr('formatted.help')]
}

let mode='video',current=null,busy=false,localEnabled=false,liveFolder=false
function controls(locked){
 busy=locked
 macControls(locked)
 for(const item of document.querySelectorAll("#local-panel button,#local-panel ot-select,#local-panel ot-check"))item.disabled=locked
 for(const node of document.querySelectorAll('#layout,#back,#next,#open-task,#open-image,[data-action],#validation button'))node.disabled=locked
 el('save').disabled=locked||!search?.export_enabled||!picked.size||picked.size>1000

 el('disk').disabled=el('refresh-disks').disabled=locked
 el('scan-disk').disabled=locked||!el('disk').value
 el('resume').disabled=locked
 for(const node of document.querySelectorAll('#rows ot-check,#rows button,#clear-picks,#all,#origin,#category,#filter,#directory-search'))node.disabled=locked
 el('choose').disabled=locked
 el('rescope').disabled=locked
 for(const key of ['folder-query','scope-folder','recursive','dirs-back','dirs-next'])el(key).disabled=locked
 el('dirs-back').disabled=locked||dirPage===0
 el('dirs-next').disabled=locked||(dirPage+1)*dirSize>=matchingDirs.length
 el('scan-scope').disabled=locked||el('scope-folder').value===''
 el('expand-packages').disabled=locked
 el('cancel').hidden=!current||!locked
 document.querySelectorAll('[data-mode]').forEach(b=>b.disabled=locked)
}
function select(key){
 el('instructions').hidden=true
 el('open-image').hidden=true

 discard()
 mode=key
 macSelect(key)
 localPanel(key)
 el('drives').hidden=!localEnabled||!['deleted','formatted','card'].includes(key)
 el('disk').replaceChildren(localOption(tr('disk.refresh'),''))
 el('scan-disk').disabled=true
 localText(el('scan-disk'),tr(key==='card'?'disk.resume':'disk.scan'))
 localText(el('disk-label'),tr(key==='card'?'disk.usb':'disk.drive'))
 localText(el('disk-note'),tr(key==='card'?'disk.imaging':'disk.healthy'))
 document.querySelectorAll('[data-mode]').forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.mode===key)))
 localText(el('heading'),modes[key][0])
 localText(el('help'),modes[key][1])
 if(key==='folder'&&localEnabled)localText(el('help'),tr('disk.local'))
 if(key==='deleted'&&localEnabled)localText(el('help'),tr('disk.search'))
 localText(el('choose'),tr(key==='video'?'video.choose':'image.open'))
 if(macModes[key])localText(el('choose'),macModes[key][2])
 localText(el('report'),'')
 localText(el('status'),tr('ready'))
}
document.querySelectorAll('[data-mode]').forEach(b=>b.onclick=()=>select(b.dataset.mode))
function render(out){
 if(out.kind==='search'){renderSearch(out);return}
 if(out.kind==='survey'){
   localText(el('status'),tr('source.complete'))
   localText(el('report'),tr('source.report',term(out.signature),localNumber(out.covered),localNumber(out.unknown_blocks)))
 }else{
   const r=out.report
   localText(el('status'),tr('structure.'+r.checks.structure))
   localText(el('report'),joinText('\n',
     tr('finding.'+r.findings[0].code),tr('video.read',localNumber(r.coverage.bytes_read),localNumber(r.coverage.length)),
     ...r.tracks.map(t=>separated(t.codec,t.dimensions?.join(' × '),inline(localNumber(Number(t.duration_ms)/1000),' s'))),
     out.decode?.status==='decoded'?tr('video.decoded',out.decode.frames):tr(out.decode?.status==='not_verified'?'video.decodeFailed':'video.unchecked')))
 }
}
function errorMessage(code,fallback,prefix='error'){
 const key=prefix+'.'+code
 if(Object.hasOwn(desktopCopy,key))return tr(key)
 return Object.hasOwn(desktopCopy,'error.'+code)?tr('error.'+code):tr(fallback)
}
function imageReceipt(result){
 if(!result)return ''
 const warning=' · Final map update unavailable'
 return result.endsWith(warning)?separated(result.slice(0,-warning.length),tr('mac.mapWarning')):result
}

el('disk').onchange=()=>{el('scan-disk').disabled=busy||!el('disk').value}
el('refresh-disks').onclick=async()=>{
 if(busy)return
 discard()
 controls(true)
 localText(el('report'),'')
 localText(el('status'),tr('disk.looking'))
 el('disk').replaceChildren(localOption(tr('disk.choose'),''))
 try{
   const list=await invoke('physical_disks',{imaging:mode==='card'})
   for(const row of list.filter(v=>!v.startup||mode==='deleted'))el('disk').add(OtterUI.option(row.label,row.id))
   localText(el('status'),tr(el('disk').options.length>1?'source.choose':'disk.empty'))
 }catch(e){localText(el('status'),errorMessage(e,'disk.failed'))}
 finally{controls(false)}
}
el('scan-disk').onclick=()=>{if(el('disk').value)run(false,el('disk').value)}
async function run(local=false,diskId=null){
 if(busy)return
 discard()
 controls(true)
 let timer,ticket
 localText(el('report'),'')
 localText(el('status'),tr('source.pick'))
 try{
   if(diskId){
     localText(el('status'),tr('disk.confirm'))
     el('disk').replaceChildren(localOption(tr('disk.refresh'),''))
   }
   ticket=diskId?await invoke('choose_disk',{id:diskId,mode:mode==='card'?'imaging':mode}):local?await invoke('choose_local_folder',{place:local===true?'folder':local}):await invoke('choose',{mode})
   liveFolder=!!local
   if(!ticket){localText(el('status'),tr('ready'));return}
   current=ticket
   localText(el('source'),tr('source.size',localEnabled&&(diskId||local)?ticket.source_label:tr(mode==='video'?'nav.video':'mac.imageLabel'),localNumber(ticket.length)))
   el('source').hidden=false
   controls(true)
   localText(el('status'),tr(mode==='video'?'busy.index':diskId?'busy.metadata':'busy.image'))
   el('progress').hidden=false
   el('progress').removeAttribute('value')
   if(mode==='folder'){
     localText(el('status'),tr('busy.folders'))
     const names=await invoke('list_folders',{id:ticket.id})
     if(current!==ticket)return
     if(!names.length){localText(el('status'),tr('scope.none'));return}
     dirs=names
     showScope()
     return
   }
   timer=setInterval(async()=>{
     const n=await invoke('progress',{id:ticket.id}).catch(()=>null)
     if(n!==null&&current===ticket){
       if(mode==='card'){
         el('progress').value=100*Number(n)/Number(ticket.length)
         if(diskId&&Number(n)>0)localText(el('status'),n===ticket.length?tr('busy.verify'):tr('busy.imaging',localNumber(Number(n)/1048576,1)))
       }
       else localText(el('status'),tr('busy.scanning',localNumber(Number(n)/1048576,1)))
     }
   },250)
   if(diskId&&mode==='card'){
     localText(el('status'),tr('busy.space',localNumber(Number(ticket.length)/1073741824,2)))
     const receipt=await invoke('image_disk',{id:ticket.id})
     if(current===ticket){
       localText(el('status'),tr(receipt?'image.verified':'image.cancelled'))
       localText(el('report'),imageReceipt(receipt))
       el('open-image').hidden=!receipt
       el('open-image').onclick=()=>{el('open-image').hidden=true;run()}

     }
     return
   }
   const out=await invoke('start',{id:ticket.id})
   if(current===ticket){render(out);return out}
 }catch(e){
   if(e==='image_interrupted'&&current===ticket){
     const checked=await invoke('progress',{id:ticket.id}).catch(()=>null)
     if(current===ticket&&checked!==null)localText(el('report'),tr('source.unverified',checked,ticket.length))
   }
   if(!ticket||current===ticket)localText(el('status'),errorMessage(e,'source.unavailable'))
 }finally{
   clearInterval(timer)
   if(ticket&&!search&&!dirs.length)await invoke('close_job',{id:ticket.id}).catch(()=>{})
   if(!search&&!dirs.length)current=null
   el('progress').hidden=true
   controls(false)
 }
}
el('choose').onclick=()=>macModes[mode]?macOpen(mode):run()
el('cancel').onclick=()=>{
 if(!current)return
 const id=current.id
 current=null
 el('cancel').hidden=true
 discard()
 macCancelled=true
 localText(el('status'),tr('cancelled'))
 invoke('close_job',{id}).catch(()=>{})
}
let prefs={},lastSelection=''
async function boot(){
 prefs=await invoke('preferences')
 await uiLanguage.init(prefs.mac,prefs.language)
 localText(el('version'),tr(prefs.preview?'version.preview':'version.licensed',prefs.version))
 localText(el('support'),[prefs.support,prefs.feedback].filter(v=>v?.startsWith('https://')).join(' · ')||tr('support.empty'))
 el('save').hidden=!prefs.preview
 el('license').hidden=!prefs.can_retry
 document.querySelector('[data-action="begin"]').hidden=!prefs.can_buy
 if(prefs.pilot)localText(document.querySelector('[data-action="begin"]'),tr('order.pilot'))

 const smoke=await invoke('workspace_ready')
 localEnabled=await invoke('local_folder_enabled')
 initMac()
 select(prefs.mac?'apple':localEnabled?'deleted':'video')
 controls(false)
 if(smoke){
   if(!el('history-go').onclick||!el('history-end').onclick||!el('local-folder').onclick)return
   for(const key of Object.keys(modes).filter(k=>!macModes[k])){
     select(key)
     const result=await run()
     if(key==='folder'){
       if(!el('recursive').checked||!dirs.includes('Photos'))return
       el('scope-folder').value=String(dirs.indexOf('Photos'))
       await scanScope()
       if(files().length!==4)return
       await preview(0)
       if(!el('preview').textContent.includes('local preview')||el('trace').hidden||!el('trace').querySelector('ot-panel'))return
       picked.add(0)
       const oldId=current.id
       await changeScope()
       if(picked.size||!el('preview').hidden||current.id===oldId)return
       el('recursive').checked=false
       await scanScope()
       if(files().length!==2||files().some(f=>!f.path.startsWith('Photos/')))return
     }
     if(key==='video'&&result?.report?.findings[0].code!=='no_index')return
     if(key==='card'&&(result?.signature!=='NTFS'||result?.covered!=='65536'))return
     if(key==='deleted'||key==='formatted'){
       if(result?.layouts[0]?.candidates[0]?.name!=='sample.txt')return
       await preview(0)
       if(!el('preview').textContent.includes('local preview'))return
     }
     if(document.body.textContent.includes('PRIVATE_MARKER'))return
   }
   if(prefs.mac&&!(await macSmoke()))return
   mode='deleted'
   clearResults()
   const candidates=Array.from({length:10000},(_,i)=>({path:'Item'+i+'/a.txt',name:'a.txt',length:'1',origin:'deleted'}))
   candidates.push({name:'lost.txt',length:'1',origin:'deleted'})
   renderSearch({layouts:[{candidates,volume_offset:'0',cluster_bytes:4096,table_offset:'0',withheld:0}]})
   el('browse').open=true
   directoryBox.scrollTop=9990*dirHeight
   paintFolders()
   if(directoryBox.scrollTop<9000*dirHeight||directoryBox.querySelectorAll('[role=option]').length>16)return
   el('directory-search').value='Item9999'
   filterFolders()
   chooseFolder(1)
   if(visible.length!==1||visible[0]!==9999)return
   el('directory-search').value=renderText(tr('folders.unknown'))
   filterFolders()
   chooseFolder(1)
   if(visible.length!==1||visible[0]!==10000)return
   await invoke('smoke_done')
 }
}
let search=null,visible=[],picked=new Set(),previewGeneration=0,dirs=[]
function discard(){
 macDiscard()
 resetHistory()
 const old=current
 current=null
 if(old)invoke('close_job',{id:old.id}).catch(()=>{})
 dirs=[]
 matchingDirs=[]
 el('source').hidden=true
 localText(el('source'),'')
 liveFolder=false
 el('recursive').checked=true
 el('rescope').hidden=el('scope-panel').hidden=true
 el('scope-folder').replaceChildren()
 localText(el('scope-hint'),'')
 el('folder-query').value=''
 el('choose').classList.remove('secondary')
 if(mode==='folder')localText(el('choose'),tr('image.open'))
 clearResults()
}
let objectURL
function clearMedia(){
 el('joins').replaceChildren()
 el('trace').hidden=true
 el('trace').replaceChildren()
 el('media').querySelector('video')?.pause()
 if(objectURL)URL.revokeObjectURL(objectURL)
 objectURL=null
 el('visual').hidden=true
 el('media').replaceChildren()
 localText(el('visual-msg'),'')
}
for(const btn of document.querySelectorAll('[data-at]'))btn.onclick=()=>{
 const v=el('media').querySelector('video')
 if(v&&Number.isFinite(v.duration))v.currentTime=Number(btn.dataset.at)*v.duration
}
function clearResults(){
 el('validation').hidden=el('checkout').hidden=true
 clearMedia()
 search=null
 previewGeneration++
 el('files').hidden=true
 el('preview').hidden=true
 localText(el('preview'),'')
 localText(el('resultMsg'),'')
 directories=[];matches=[];folderChoice='';el('browse').open=false
 for(const id of ['rows','folder','layout'])el(id).replaceChildren()
 el('filter').value=el('size-filter').value=''
 picked.clear()
}
const folderOf=f=>!f.path?'?':f.path.includes('/')?'/'+f.path.slice(0,f.path.lastIndexOf('/')):'/'
const layoutIndex=()=>Number(el('layout').value)
const files=()=>search.layouts[layoutIndex()].candidates
function renderSearch(out){
 if(!out.layouts.length){
   localText(el('status'),tr(mode==='fragments'?'results.noFragments':'results.noTable'))
   return
 }
 search=out
 el('resume').hidden=!out.export_enabled
 el('files').hidden=false
 out.layouts.forEach((v,i)=>{
   let label
   if(historyLabel)label=historyLabel
   else if(macModes[mode])label=tr('layout.mac',macLabel,i+1,localNumber(v.candidates.length))
   else{
     const origin=v.candidates[0]?.origin
     const kind=origin==='silent_avc_excerpt_unverified'?tr('layout.silent'):
       mode==='fragments'?tr('layout.fragments'):
       mode==='card'?(i===0?tr('layout.card'):tr('layout.previous',i)):
       origin==='anonymous_content'?tr('layout.anonymous'):
       mode==='formatted'?tr('layout.earlier',i+1):
       tr(mode==='folder'?'layout.scope':'layout.deleted')
     label=separated(kind,tr('layout.partition',v.volume_offset,v.cluster_bytes),
       mode==='card'||v.table_offset==='0'?'':tr('layout.mft',v.table_offset))
   }
   el('layout').add(localOption(label,String(i)))
 })

 changeLayout()
}
function changeLayout(){
 clearMedia()
 previewGeneration++
 picked.clear()
 el('filter').value=el('size-filter').value=''
 el('preview').hidden=true
 localText(el('resultMsg'),tr(search.export_enabled?'results.export':'results.previewOnly'))
 const layout=search.layouts[layoutIndex()]
 el('package-toggle').hidden=!macModes[mode]||!layout.candidates.some(f=>macPackage(f))
 el('expand-packages').checked=false
 localText(el('status'),tr('results.count',localNumber(layout.candidates.length)))
 const where=historyLabel|| (mode==='folder'?scopeDescription():macModes[mode]?macSummary:'')
 localText(el('report'),joinText('\n',where,
   search.metadata_read?tr('mac.indexBytes',localNumber(search.metadata_read)):'',
   search.skipped_partitions?tr('results.skipped',search.skipped_partitions):'',
   layout.limited?tr('results.limited'):'',tr('results.withheld',localNumber(layout.withheld))))

 if(layout.excluded?.length){
   const details=document.createElement('ot-panel')
   const summary=document.createElement('ot-summary'),list=document.createElement('ol')
   localText(summary,tr('results.conflict',localNumber(layout.excluded.length)))
   for(const span of layout.excluded){
     const row=document.createElement('li')
     localText(row,tr('results.range',term(span.reason),span.start,span.end))
     list.append(row)
   }
   details.append(summary,list)
   el('report').append(details)
 }
 if(!layout.candidates.length&&historyLabel)localText(el('resultMsg'),tr('local.empty'))
 else if(!layout.candidates.length&&mode==='folder')localText(el('resultMsg'),tr('results.empty'))
 el('category').value=''
 el('origin').replaceChildren(localOption(tr('results.methods'),''))
 for(const key of new Set(files().map(f=>f.origin)))el('origin').add(localOption(term(key),key))
 directories=[...new Set(files().map(folderOf))].sort()
 resetFolders()
 refresh()
}
let directories=[],matches=[],folderChoice='',activeDir=0
const directoryBox=el('folder'),dirHeight=30
const dirLabel=name=>name==='?'?tr('folders.unknown'):name||tr('folders.all')
function resetFolders(){
 folderChoice=''
 el('browse').open=false
 localText(el('chosen-folder'),dirLabel(''))
 el('directory-search').value=''
 filterFolders()
}
function filterFolders(){
 const q=el('directory-search').value.trim().toLowerCase()
 matches=['',...directories.filter(key=>renderText(dirLabel(key)).toLowerCase().includes(q))]
 activeDir=q&&matches.length>1?1:0
 directoryBox.scrollTop=0
 paintFolders()
}
function chooseFolder(index){
 if(busy||!search||index>=matches.length)return
 folderChoice=matches[index]
 localText(el('chosen-folder'),dirLabel(folderChoice))
 el('browse').open=false
 el('chosen-folder').focus()
 refresh()
}
function paintFolders(){
 if(!matches.length)return
 const start=Math.max(0,Math.floor(directoryBox.scrollTop/dirHeight)-4)
 const end=Math.min(matches.length,start+16)
 const container=document.createElement('div')
 container.style.paddingTop=start*dirHeight+'px'
 container.style.paddingBottom=(matches.length-end)*dirHeight+'px'
 directoryBox.removeAttribute('aria-activedescendant')
 for(let i=start;i<end;i++){
   const key=matches[i],row=document.createElement('div')
   localText(row,dirLabel(key))
   localAttr(row,'data-tip',dirLabel(key))
   row.id='dir-'+i
   row.setAttribute('role','option')
   row.setAttribute('aria-selected',String(key===folderChoice))
   row.setAttribute('aria-posinset',String(i+1))
   row.setAttribute('aria-setsize',String(matches.length))
   if(i===activeDir){
     row.className='active'
     directoryBox.setAttribute('aria-activedescendant',row.id)
   }
   row.onclick=()=>chooseFolder(i)
   container.append(row)
 }
 directoryBox.replaceChildren(container)
}
directoryBox.onscroll=paintFolders
el('directory-search').oninput=filterFolders
el('directory-search').onkeydown=e=>{
 if(e.key==='ArrowDown'){e.preventDefault();directoryBox.focus()}
 if(e.key==='Enter')chooseFolder(activeDir)
}
directoryBox.onkeydown=e=>{
 if(e.key==='Enter'||e.key===' '){e.preventDefault();chooseFolder(activeDir);return}
 const move={ArrowUp:-1,ArrowDown:1,PageDown:6,PageUp:-6,Home:-matches.length,End:matches.length}[e.key]
 if(move===undefined)return
 e.preventDefault()
 activeDir=Math.min(matches.length-1,Math.max(0,activeDir+move))
 const offset=activeDir*dirHeight
 if(offset<directoryBox.scrollTop)directoryBox.scrollTop=offset
 if(offset+dirHeight>directoryBox.scrollTop+directoryBox.clientHeight)directoryBox.scrollTop=offset+dirHeight-directoryBox.clientHeight
 paintFolders()
}
el('clear-picks').onclick=()=>{if(!busy&&search){picked.clear();refresh(true)}}
function totals(){
 const selection=[current?.id,layoutIndex(),...[...picked].sort((a,b)=>a-b)].join('-')
 if(selection!==lastSelection){
   el('validation').hidden=el('checkout').hidden=true
   el('checkout').value=''
   lastSelection=selection
 }
 for(const node of document.querySelectorAll('[data-action]'))node.disabled=busy||!picked.size||picked.size>1000||!search?.export_enabled

 const bytes=[...picked].reduce((n,i)=>n+Number(files()[i].length),0)
 localText(el('count'),tr('results.totals',localNumber(picked.size),localNumber(bytes/1048576,2),localNumber(visible.length)))
 el('clear-picks').disabled=busy||!picked.size
 el('all').indeterminate=visible.some(i=>picked.has(i))&&visible.some(i=>!picked.has(i))
 el('all').checked=visible.length>0&&visible.every(i=>picked.has(i))
 el('save').disabled=busy||!search?.export_enabled||!picked.size||picked.size>1000
}
let page=0
const perPage=100
el('back').onclick=()=>{page--;refresh(true)}
el('next').onclick=()=>{page++;refresh(true)}
function category(file){
 const name=file.name
 if(file.profile?.possible_proxy)return 'proxy'
 if(/\.lrv$|(?:^|[_.-])proxy[_.-]/i.test(name))return 'proxy'
 if(/\.(mp4|mov|m4v|avi|mkv|h264|mts)$/i.test(name))return 'video'
 if(/\.(jpg|jpeg|png|tif|tiff|heic|dng|cr2)$/i.test(name))return 'photo'
 if(/\.(docx?|xlsx?|pptx?|pdf|txt|rtf|csv)$/i.test(name))return 'document'
 return 'other'
}
function macPackage(file){
 return file.path?.match(/^(.+?\.(?:app|bundle|framework|photoslibrary|photolibrary|pages|numbers|key|rtfd|pkg|xcodeproj|band|logicx|imovielibrary))\//i)?.[1]
}
el('expand-packages').onchange=()=>{picked.clear();clearMedia();previewGeneration++;el('preview').hidden=true;refresh()}
function refresh(keep=false){
 if(keep!==true)page=0
 if(!search)return
 const q=el('filter').value.trim().toLowerCase(),folder=folderChoice
 const rows=document.createDocumentFragment()
 visible=[]
 files().forEach((file,i)=>{
   const size=Number(file.length)/1048576
   if(el('size-filter').value&&el('size-filter').value!==(size<1?'s':size<100?'m':'l'))return
   if(folder&&folderOf(file)!==folder)return
   if(el('origin').value&&file.origin!==el('origin').value)return
   if(el('category').value&&category(file)!==el('category').value)return
   if(!(file.path||file.name).toLowerCase().includes(q))return
   visible.push(i)
 })
 const packages=new Map()
 if(!el('package-toggle').hidden&&!el('expand-packages').checked){
    const groups=new Map()
    visible=visible.filter(i=>{
      const name=macPackage(files()[i])
      if(!name)return true
      if(groups.has(name)){groups.get(name).indices.push(i);return false}
      const bundle={name,indices:[i]}
      groups.set(name,bundle)
      packages.set(i,bundle)
      return true
    })
 }
 const total=visible.length
 page=Math.max(0,Math.min(page,Math.ceil(total/perPage)-1))
 el('pager').hidden=total<=perPage
 localText(el('page-info'),tr('results.page',page+1,Math.ceil(total/perPage),localNumber(total)))
 el('back').disabled=page===0
 el('next').disabled=(page+1)*perPage>=total
 visible=visible.slice(page*perPage,(page+1)*perPage)
 const representatives=visible
 visible=representatives.flatMap(i=>packages.get(i)?.indices||[i])
 for(const i of representatives){
   const file=files()[i]
   const row=document.createElement('div'),check=document.createElement('ot-check'),btn=OtterUI.create('button','btn btn-ghost'),size=document.createElement('span')
   row.className='row'
   localAttr(check,'aria-label',tr('results.select',file.name))
   check.checked=picked.has(i)
   check.disabled=busy
   check.onchange=()=>{if(check.checked)picked.add(i);else picked.delete(i);totals()}
   let caption=file.path||separated(tr(file.origin.startsWith('anonymous_')?'results.noName':'results.orphan'),file.name)
   if(mode==='card'){
     const method=file.origin.includes('deleted')?'results.deleted':file.origin==='previous_card_layout_guess'?'results.previous':'results.live'
     caption=tr('results.tag',tr(method),caption)
   }
   if(mode==='fragments')caption=tr('results.tag',tr(file.samples?'results.excerpt':'results.rebuilt'),file.name)
   if(file.origin==='avc_decode_failed')caption=tr('results.tag',tr('results.decodeFailed'),file.name)
   if(file.origin==='avc_decoded_origin_unverified')caption=tr('results.tag',term('decoded'),file.name)
   if(category(file)==='proxy')caption=tr('results.tag',tr('results.proxy'),caption)

   btn.disabled=busy
   btn.onclick=()=>preview(i)
   localText(size,inline(localNumber(file.length),' B'))
   if(packages.has(i)){
     const {name,indices}=packages.get(i)
     caption=tr('results.package',name,localNumber(indices.length))
     btn.onclick=()=>{el('expand-packages').checked=true;el('expand-packages').onchange();el('filter').value=name+'/';refresh()}
     check.checked=indices.every(n=>picked.has(n))
     check.indeterminate=!check.checked&&indices.some(n=>picked.has(n))
     localAttr(check,'aria-label',tr('results.packageSelect',name))
     check.onchange=()=>{for(const n of indices)if(check.checked)picked.add(n);else picked.delete(n);totals()}
     localText(size,inline(localNumber(indices.reduce((sum,n)=>sum+Number(files()[n].length),0)),' B'))
   }
   if((file.apple||historyLabel)&&!packages.has(i))caption=tr('results.tag',term(file.origin),caption)
   localText(btn,caption)
   row.append(check,btn,size)
   rows.append(row)
 }
 el('rows').replaceChildren(rows)
 el('no-files').hidden=representatives.length!==0
 totals()
}
// The sample chart shows decode order only. A discontinuity is never
// converted into a fabricated duration or joined to another excerpt.
function showEvidence(item,evidence,spans){
 const trace=el('trace'),file=files()[item]
 trace.replaceChildren()
 trace.hidden=false
 const line=(tag,text)=>{
   const element=document.createElement(tag)
   localText(element,text)
   trace.append(element)
   return element
 }
 line('b',file.path||file.name)
 if(file.apple){
   const a=file.apple
   line('p',tr('preview.metadata',a.format,term(a.view),a.xid,a.record))
   line('p',tr('preview.dates',uiLanguage.date(a.created_unix_ns),uiLanguage.date(a.modified_unix_ns)))
   line('p',tr('preview.attributes'))

 }
 if(file.profile){
   line('p',separated(file.profile.width+' × '+file.profile.height,tr(file.profile.possible_proxy?'preview.proxy':'preview.quality')))
 }
 if(file.samples){
   const total=file.samples.total
   const windows=files().map((f,i)=>({f,i})).filter(({f})=>f.samples&&f.record_id===file.record_id&&f.samples.total===total)
   const bar=line('canvas',tr('preview.coverage'))
   bar.width=1200
   bar.height=16
   const ctx=bar.getContext('2d')
   if(ctx&&total){
     ctx.fillStyle='#dddfdc'
     ctx.fillRect(0,0,bar.width,bar.height)
     for(const {f,i} of windows){
       ctx.fillStyle=i===item?'#125a50':'#8fcaab'
       ctx.fillRect(f.samples.first/total*bar.width,0,f.samples.count/total*bar.width,bar.height)
     }
   }
   const covered=windows.reduce((sum,{f})=>sum+f.samples.count,0)
   line('p',tr('preview.samples',localNumber(covered),localNumber(total)))
   for(const {f,i} of windows){
     const first=f.samples.first
     const btn=line('button',tr('preview.segment',first+1,first+f.samples.count))
     btn.className='btn btn-ghost'
     btn.setAttribute('aria-pressed',String(i===item))
     btn.disabled=busy
   btn.onclick=()=>preview(i)
   }
 }else if(evidence.tracks.length){
   for(const t of evidence.tracks){
     line('p',tr('preview.track',term(t.kind),t.codec,localNumber(t.samples),localNumber(Number(t.duration_ms)/1000,2)))
   }
   if(mode==='fragments')line('p',tr(file.origin==='avc_decode_failed'?'preview.damaged':'preview.origin'))
 }else if(file.origin==='recycle_pair'){
   line('p',tr('preview.recycle'))
 }else if(!file.path){
   line('p',tr('preview.noFolder'))
 }
 if(spans?.[0]){
   const [count,list]=spans
   const details=line('ot-panel',''),summary=document.createElement('ot-summary'),ol=document.createElement('ol')
   localText(summary,separated(tr('preview.ranges',localNumber(count)),count>list.length?tr('preview.firstRanges',list.length):''))
   for(const [start,stop] of list){
     const li=document.createElement('li')
     li.textContent=start+' → '+stop
     ol.append(li)
   }
   details.append(summary,ol)
 }else if(!file.samples)line('p',tr('preview.inline'))
}
async function preview(item){
 if(!current||busy)return
 const g=++previewGeneration
 clearMedia()
 el('preview').hidden=false
 localText(el('preview'),tr('preview.read'))
 const f=files()[item]
 const reply=await invoke('preview',{id:current.id,layout:layoutIndex(),item}).catch(()=>null)
 if(g!==previewGeneration)return
 el('preview').hidden=false
 const data=reply?.bytes
 if(!data){localText(el('preview'),tr('preview.unavailable'));return}
 const text=new TextDecoder().decode(Uint8Array.from(data)).replace(/[\x00-\x08\x0b-\x1f\x7f]/g,'·')
 const hex=data.slice(0,32).map(b=>b.toString(16).padStart(2,'0')).join(' ')
 const evidence=reply.evidence
 showEvidence(item,evidence,reply.spans)
 const detail=separated(evidence.format==='unknown'?term('unknown'):evidence.format,term(evidence.result),
   term(evidence.detail),evidence.dimensions?.join(' × '),evidence.thumbnail?tr('preview.thumbnail'):'',
   ...evidence.tracks.map(t=>inline(t.codec,' ',localNumber(Number(t.duration_ms)/1000,2),' s')))
 localText(el('preview'),tr('preview.text',detail,term(f.origin),f.apple?.record??f.record_id,f.sha256,data.length,text,hex))

 if(!['image_decoded','index_checked'].includes(evidence.result)||!current)return
 el('visual').hidden=false
 const msg=el('visual-msg')
 if(Number(f.length)>16777216){localText(msg,tr('preview.limit'));return}
 const payload=await invoke('preview_media',{id:current.id,layout:layoutIndex(),item}).catch(()=>null)
 if(g!==previewGeneration)return
 if(!payload){localText(msg,tr('preview.failed'));return}
 const photo=evidence.result==='image_decoded'
 const media=document.createElement(photo?'img':'video')
 media.oncontextmenu=e=>e.preventDefault()
 if(!photo){
   media.setAttribute('controlsList','nodownload noremoteplayback')
   let position=0
   for(const [start,end] of reply.spans[1].slice(0,-1)){
     position+=Number(BigInt(end)-BigInt(start))
     const btn=OtterUI.create('button','btn btn-ghost'),at=position/Number(f.length)
     localText(btn,tr('preview.join',Math.round(at*100)))
     localAttr(btn,'data-tip',tr('preview.joinHint'))
     btn.onclick=()=>{if(Number.isFinite(media.duration))media.currentTime=Math.max(0,at*media.duration-1)}
     el('joins').append(btn)
   }
   media.muted=true
   media.preload='metadata'
 }else localAttr(media,'alt',tr('preview.photo'))
 media.onerror=()=>{if(g===previewGeneration)localText(msg,tr('preview.decoder'))}
 objectURL=URL.createObjectURL(new Blob([payload],{type:photo?'image/jpeg':'video/mp4'}))
 media.src=objectURL
 el('media').replaceChildren(photo?media:OtterUI.player(media))
 el('seek').hidden=photo
 localText(msg,tr(photo?'preview.image':'preview.points'))
}
el('size-filter').onchange=el('origin').onchange=el('category').onchange=refresh
el('filter').oninput=refresh
el('layout').onchange=changeLayout
el('all').onchange=()=>{
 for(const i of visible)if(el('all').checked)picked.add(i);else picked.delete(i)
 refresh(true)
}
el('open-task').onclick=async()=>{
 if(busy)return
 controls(true)
 try{
   const hint=await invoke('task_hint')
   if(!hint)return
   if(hint.input==='history')hint.mode=prefs.mac?'apple':'deleted'
   if(!modes[hint.mode])throw Error()
   select(hint.mode)
   el('mac-recursive').checked=el('mac-deep').checked=hint.recursive!==false
   el('history-deep').checked=el('recursive').checked=hint.recursive!==false
   const scope=hint.recursive==null?'':tr(hint.recursive?'scope.recursive':'scope.direct')
   localText(el('instructions'),tr('task.instruction',separated(term(hint.input),scope),hint.layout+1,hint.count))
   el('instructions').hidden=false
 }catch{localText(el('status'),tr('task.invalid'))}
 finally{controls(false);if(search)totals()}
}
async function confirmFormat(id,writing){
 if(!writing||!prefs.mac||!['apple','logical','research'].includes(mode))return {}
 const accepted=await OtterUI.confirmAction(renderText(tr('save.ordinary')),renderText(tr('save.confirm')))
 return accepted&&current?.id===id?{ordinaryConfirmed:true}:null
}
for(const btn of document.querySelectorAll('[data-action]'))btn.onclick=async()=>{
 if(!current||busy||!picked.size)return
 const id=current.id,action=btn.dataset.action,msg=el('resultMsg'),box=el('validation')
 controls(true)
 el('checkout').hidden=true
 localText(msg,tr(action==='check'?'task.checking':'task.select'))
 try{
   const confirmation=await confirmFormat(id,['check','retry'].includes(action))
   if(!confirmation||current?.id!==id){localText(msg,tr('task.cancelled'));return}
   const result=await invoke('batch_action',{...confirmation,id,action,layout:layoutIndex(),items:[...picked]})
   if(current?.id!==id)return
   if(!result){localText(msg,tr('task.cancelled'));return}
   if(result.state==='Checked'){
     box.hidden=false
     const list=document.createElement('ol'),title=document.createElement('b')
     title.textContent='DiskOtter-'+result.batch+' · '+result.configuration
     box.replaceChildren(title,list)
     for(const row of result.rows){
       const li=document.createElement('li')
       localText(li,separated(files()[row.item].name,tr(row.matched?'task.matched':'task.failed'),term(row.result),term(row.detail),row.thumbnail?tr('task.thumbnail'):'',term(row.decode?.status)))
       list.append(li)
     }
     localText(msg,tr('task.saved',localNumber(Number(result.bytes)/1048576,2),localNumber(Number(result.space)/1048576,0),tr(!result.enough?'task.space':result.eligible?'task.eligible':'task.unavailable')))
   }else{
     const key='order.'+result.state
     const state=result.delivered?tr('order.delivered'):Object.hasOwn(desktopCopy,key)?tr(key):result.state
     localText(msg,separated(state,tr('order.number',result.order),result.checkout?tr('order.checkout'):''))
     if(result.checkout){el('checkout').hidden=false;el('checkout').value=result.checkout;el('checkout').select()}

   }
 }catch(e){if(current?.id===id)localText(msg,joinText(' ',errorMessage(e,'order.stopped'),action==='retry'?tr('order.useReceipt'):''))}
 finally{controls(false);if(search)totals()}
}
el('resume').onclick=async()=>{
 if(!current||busy||!search)return
 const ticket=current,layout=layoutIndex()
 controls(true)
 el('layout').disabled=true
 localText(el('resultMsg'),tr('task.previous'))
 try{
   const selection=await invoke('load_batch',{id:ticket.id,layout})
   if(current!==ticket)return
   if(selection){
     picked=new Set(selection)
     resetFolders()
     el('filter').value=el('category').value=el('origin').value=''
     refresh()
     localText(el('resultMsg'),tr('task.review'))
   }else localText(el('resultMsg'),tr('task.none'))
 }catch(e){if(current===ticket)localText(el('resultMsg'),errorMessage(e,'task.mismatch'))}
 finally{el('layout').disabled=false;controls(false);if(search)totals()}
}
el('save').onclick=async()=>{
 if(!search||busy||!current)return
 const id=current.id
 controls(true)
 el('layout').disabled=el('save').disabled=true
 localText(el('resultMsg'),tr('save.destination'))
 try{
   const confirmation=await confirmFormat(id,true)
   if(!confirmation||current?.id!==id){localText(el('resultMsg'),tr('save.cancel'));return}
   const count=await invoke('save_candidates',{...confirmation,id,layout:layoutIndex(),items:[...picked]})
   if(current?.id===id)localText(el('resultMsg'),count?tr('save.verified',count):tr('save.cancel'))
 }catch(e){

   if(current?.id===id)localText(el('resultMsg'),errorMessage(e,'save.stopped','save'))
 }finally{
   controls(false)
   el('layout').disabled=false
   if(search)totals()
 }
}
function scopeDescription(){
 const v=el('scope-folder').value
 if(!v)return tr('scope.start')
 return separated('/'+dirs[Number(v)],tr(el('recursive').checked?'scope.recursive':'scope.direct'))
}
function describeScope(){
 localText(el('scope-hint'),scopeDescription())
 el('scan-scope').disabled=busy||!el('scope-folder').value
}
const dirSize=250
let dirPage=0,matchingDirs=[]
function renderDirs(keep=''){
 const start=dirPage*dirSize
 const nodes=document.createDocumentFragment()
 for(const i of matchingDirs.slice(start,start+dirSize))nodes.append(OtterUI.option('/'+dirs[i],String(i)))
 el('scope-folder').replaceChildren(nodes)
 el('scope-folder').value=keep
 el('more-folders').hidden=matchingDirs.length<=dirSize
 localText(el('dirs-page'),tr('scope.page',dirPage+1,Math.ceil(matchingDirs.length/dirSize),localNumber(matchingDirs.length)))
 el('dirs-back').disabled=busy||!dirPage
 el('dirs-next').disabled=busy||start+dirSize>=matchingDirs.length
 describeScope()
 if(!matchingDirs.length)localText(el('scope-hint'),tr('scope.noMatch'))
}
el('dirs-back').onclick=()=>{dirPage--;renderDirs()}
el('dirs-next').onclick=()=>{dirPage++;renderDirs()}
function filterDirs(keep=''){
 const q=el('folder-query').value.toLowerCase().trim()
 matchingDirs=[]
 dirs.forEach((name,i)=>{if(!q||name.toLowerCase().includes(q))matchingDirs.push(i)})
 const index=keep===''?-1:matchingDirs.indexOf(Number(keep))
 dirPage=Math.floor(Math.max(0,index)/dirSize)
 renderDirs(keep)
}
function showScope(keep=''){
 el('scope-panel').hidden=false
 el('rescope').hidden=true
 el('folder-query').value=''
 el('choose').classList.add('secondary')
 localText(el('rescope'),tr(liveFolder?'scope.changeDepth':'scope.change'))
 localText(el('choose'),tr('image.another'))
 localText(el('status'),tr(liveFolder?'scope.confirm':'scope.choose'))
 localText(el('scope-label'),tr(liveFolder?'scope.selected':'scope.label'))
 el('folder-query').hidden=liveFolder
 if(liveFolder){
   localText(el('choose'),tr('image.open'))
   keep='0'
 }
 localText(el('report'),'')
 filterDirs(keep)
 el(liveFolder?'recursive':'folder-query').focus()
}
async function changeScope(){
 if(busy||!current)return
 const keep=el('scope-folder').value
 controls(true)
 const previous=current
 clearResults()
 try{
   const next=await invoke('change_folder',{id:previous.id})
   if(previous!==current){await invoke('close_job',{id:next.id}).catch(()=>{});return}
   current=next
   showScope(keep)
 }catch{
   discard()
   localText(el('status'),tr('source.reopen'))
 }finally{controls(false)}
}
async function scanScope(){
 if(!current||busy||!el('scope-folder').value)return
 const ticket=current
 const scope={index:Number(el('scope-folder').value),recursive:el('recursive').checked}
 controls(true)
 el('scope-panel').hidden=true
 localText(el('status'),tr('scope.checking'))
 localText(el('report'),scopeDescription())
 el('progress').hidden=false
 try{
   const out=await invoke('start',{id:ticket.id,scope})
   if(ticket!==current)return
   render(out)
   el('rescope').hidden=false
 }catch{
   if(ticket!==current)return
   discard()
   localText(el('status'),tr('scope.unverified'))
 }finally{el('progress').hidden=true;controls(false)}
}
el('folder-query').oninput=()=>filterDirs()
el('scope-folder').onchange=el('recursive').onchange=describeScope
el('scan-scope').onclick=scanScope
el('rescope').onclick=changeScope
boot().catch(()=>localText(el('status'),tr('workspace.error')))
