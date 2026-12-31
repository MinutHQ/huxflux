import { sha256 } from "../format/sha256.ts"

/** What a page could not load. It comes from the page itself, so it's a claim: show it as text and nothing more. */
export const BLOCKED = "common-artifacts/blocked"
export const PROBED = "common-artifacts/probed"

/** Runs in the page before everything else, and says what is missing. It leaves nothing behind. */
export const reporter = (folder: string): string =>
  `<script>(()=>{const say=(why,address)=>parent.postMessage({type:"${BLOCKED}",why,address:String(address).slice(0,2000)},"*")
addEventListener("securitypolicyviolation",(event)=>say("not_allowed",event.blockedURI))
addEventListener("error",({target})=>{const address=target instanceof Element&&(target.currentSrc||target.src||target.href)
if(address&&String(address).startsWith(${JSON.stringify(folder)}))say("not_found",address)},true)
document.currentScript.remove()})()</script>`

/** Runs in the outer page. Passes on only what the two sides may say to each other. */
export const RELAY = `const frame=document.querySelector("iframe")
addEventListener("message",({source,data})=>{
if(!data||parent===window)return
const isRpc=data.jsonrpc==="2.0"
if(source===parent&&isRpc)frame.contentWindow.postMessage(data,"*")
if(source!==frame.contentWindow)return
if(isRpc&&String(data.method).startsWith("artifacts/"))parent.postMessage(data,"*")
if(data.type==="${BLOCKED}")parent.postMessage({type:data.type,why:String(data.why),address:String(data.address)},"*")
if(data.type==="${PROBED}")parent.postMessage({type:data.type,found:data.found},"*")})
addEventListener("securitypolicyviolation",({blockedURI})=>parent.postMessage({type:"${BLOCKED}",why:"left",address:blockedURI},"*"))`

function hashOf(script: string): string {
  const bytes = sha256(new TextEncoder().encode(script)).match(/../g) ?? []
  return `sha256-${btoa(String.fromCharCode(...bytes.map((byte) => Number.parseInt(byte, 16))))}`
}

export const RELAY_HASH = hashOf(RELAY)
