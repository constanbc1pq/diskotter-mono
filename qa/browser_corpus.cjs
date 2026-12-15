// Replay fixed fixtures through the actual UI worker with network disabled.
const {chromium,webkit,firefox}=require('playwright-core')
const fs=require('node:fs')
const path=require('node:path')
const assert=require('node:assert/strict')
const {pathToFileURL}=require('node:url')
const dir=path.resolve(process.argv[2])
const expected=JSON.parse(fs.readFileSync(path.join(dir,'native.json')))
async function run(name){
 const options={chrome:[chromium,{channel:'chrome'}],edge:[chromium,{channel:'msedge'}],firefox:[firefox,{}],webkit:[webkit,{}]}
 const [engine,config]=options[name]
 const browser=await engine.launch(config)
 try{
   const page=await browser.newPage()
   const external=[]
   page.context().on('request',req=>{if(/^https?:/.test(req.url()))external.push(req.resourceType())})
   await page.goto(pathToFileURL(path.resolve('apps/web/dist/en/tools/mp4-check/index.html')).href)
   await page.context().setOffline(true)
   let count=0
   for(const [file,gold] of Object.entries(expected)){
     await page.setInputFiles('#file',path.join(dir,file))
     await page.waitForSelector('#result:visible',{timeout:8000})
     const actual=await page.evaluate(()=>result)
     assert.deepEqual(actual,gold,file)
     count++
     await page.evaluate(()=>document.querySelector('#reset').click())
   }
   assert.equal(count,100)
   assert.equal(external.length,0)
   console.log(name,browser.version(),count,'matching reports, zero external requests')
 } finally{await browser.close()}
}
;(async()=>{for(const name of process.argv.slice(3))await run(name)})().catch(e=>{console.error(e);process.exitCode=1})
