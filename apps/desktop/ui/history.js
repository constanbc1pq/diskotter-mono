'use strict'
let historyLabel=null,historyChoices=null
function resetHistory(){
 historyLabel=historyChoices=null
 el('history-pick').hidden=el('history-end').hidden=true
 el('history-version').replaceChildren()
 localText(el('history-help'),'')
}
function localPanel(key){
 const mac=prefs.mac&&key==='apple'
 el('local-panel').hidden=!mac&&!(localEnabled&&['folder','deleted'].includes(key))
 el('local-previous').hidden=mac
 el('local-home').hidden=el('local-startup').hidden=!mac
 localText(el('local-trash'),tr(mac?'local.trash':'local.bin'))
 el('history-deep').checked=true
}
function showHistory(info){
 historyChoices=info
 el('source').hidden=false
 localText(el('source'),info.location)
 el('history-version').replaceChildren()
 for(const item of info.versions){
   const title=tr('local.'+item.kind)
   el('history-version').add(localOption(separated(title,item.label),item.id))
 }
 el('history-pick').hidden=false
 el('mac-devices').hidden=true
 el('history-end').hidden=false
 localText(el('status'),tr('local.ready'))
 updateHistoryHelp()
}
function updateHistoryHelp(){
 const entry=historyChoices.versions[el('history-version').selectedIndex]
 const empty=historyChoices.versions.length===1&&entry.kind==='compare'
 const why=historyChoices.unavailable?'local.cannotList':'local.noVersions'
 const tip=entry.kind==='snapshot'&&prefs.mac?'local.macSnapshot':'local.help.'+entry.kind
 localText(el('history-help'),joinText(' ',empty?tr(why):'',tr(tip)))
 localText(el('history-go'),tr(entry.kind==='compare'?'local.browse':'local.go'))
}
async function openHistory(place){
 if(busy)return
 discard()
 controls(true)
 localText(el('status'),tr('local.looking'))
 localText(el('report'),'')
 try{
   const info=await invoke('history_locations',{place})
   if(info)showHistory(info)
   else localText(el('status'),tr('ready'))
 }catch(e){
   localText(el('status'),errorMessage(e,'error.history_unavailable'))
 }finally{ controls(false) }
}
for(const button of document.querySelectorAll('[data-local]'))button.onclick=()=>{
 if(busy)return
 const place=button.dataset.local
 if(prefs.mac){
   if(place==='folder')return macOpen('finder')
   return openHistory(place)
 }
 if(place==='trash'||place==='previous')return openHistory(place==='previous'?'folder':place)
 if(mode!=='folder')select('folder')
 return run(place)
}
el('history-version').onchange=updateHistoryHelp
el('history-end').onclick=()=>select(mode)
el('history-go').onclick=async()=>{
 if(!historyChoices||busy)return
 const entry=historyChoices.versions[el('history-version').selectedIndex]
 const recursive=el('history-deep').checked
 const display=separated(tr('local.'+entry.kind),entry.label,tr(recursive?'scope.recursive':'scope.direct'))
 const key=entry.id
 resetHistory()
 controls(true)
 el('progress').hidden=false
 el('progress').removeAttribute('value')
 localText(el('status'),tr('local.checking'))
 let ticket
 try{
   ticket=await invoke('history_open',{key,recursive})
   if(!ticket){select(mode);return}
   current=ticket
   historyLabel=display
   controls(true)
   const out=await invoke('start',{id:ticket.id})
   if(current!==ticket)return
   el('history-end').hidden=false
   renderSearch(out)
 }catch(e){
   if(!ticket||current===ticket){
     discard()
     localText(el('status'),errorMessage(e,'error.history_unavailable'))
   }
 }finally{
   el('progress').hidden=true
   controls(false)
 }
}
