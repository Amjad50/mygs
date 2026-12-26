package app.mygs.core.library

import org.json.JSONObject
import java.io.File
import app.mygs.core.hosts.PairedHost

/**
 * The library each host sent last, kept so the app opens on it before any host answers.
 * One owner (the [LibraryModel]), one file per host in the folder `library` beside [old]: a line with the version and
 * the body's ETag, then the body as it was sent. Each is written whole to a temporary file and renamed; it sits in the
 * app's private files. A missing, damaged or unknown-version file reads as nothing kept, for its own host only.
 * [old] is the one file of every host an older build wrote (versions 1, without ETags, and 2): it is read once and replaced.
 */
class LibrarySnapshot(private val old:File) {
 private val folder=File(old.parentFile,"library")
 /** What each file holds, as a hash: an answer that changes nothing writes nothing, and no body stays in memory for it. */
 private val written=HashMap<String,Int>()
 private var early:Map<String,KeptLibrary>?=null
 private var asked=false
 /** What an older build kept ([old]) and could not be moved to its host's own file: tried once a run. */
 private var left:Map<String,KeptLibrary>?=null

 /** Reads the files ahead of [read], on another thread; that one takes them. */
 @Synchronized fun preload(){if(!asked)early=load()}
 /** Each host's last `GET /mygs/v1/library` body and its ETag, by host id. */
 @Synchronized fun read():Map<String,KeptLibrary> {asked=true;return early?.also{early=null}?:load()}

 private fun load():Map<String,KeptLibrary> {
  val left=replaceOld()
  return left+files().mapNotNull{f->kept(f)?.let{f.name to it}}.onEach{(id,k)->written[id]=k.hashCode()}
 }
 private fun files()=folder.listFiles().orEmpty().filter{!it.name.endsWith(TMP)}
 private fun kept(file:File):KeptLibrary? =runCatching{file.bufferedReader().use{r->
  val (version,etag)=r.readLine().split(' ',limit=2)
  if(version!="$VERSION")null else KeptLibrary(r.readText(),etag.ifEmpty{null})
 }}.getOrNull()

 @Synchronized fun put(hostId:String,body:String,etag:String?){
  replaceOld()
  val next=KeptLibrary(body,etag?.ifEmpty{null})
  if(written[hostId]!=next.hashCode()&&write(hostId,next))written[hostId]=next.hashCode()
 }
 /** Only [hostIds] stay: a host no longer paired, or one that removed this device, leaves. */
 @Synchronized fun keep(hostIds:Set<String>){
  replaceOld()
  files().filter{it.name !in hostIds}.forEach{it.delete();written.remove(it.name)}
 }
 private fun write(hostId:String,k:KeptLibrary)=runCatching{
  // The id names the file: only a plain one does.
  require(hostId.isNotEmpty()&&hostId.all{it.isLetterOrDigit()})
  folder.mkdirs()
  val tmp=File(folder,hostId+TMP)
  tmp.bufferedWriter().use{it.write("$VERSION ${k.etag.orEmpty()}\n");it.write(k.body)}
  tmp.renameTo(File(folder,hostId)).also{if(!it)tmp.delete()}
 }.getOrDefault(false)

 /** The old file goes once each host's library reads back from its own; a newer answer already there stays. Returns those that could not be moved. */
 private fun replaceOld()=left?:run{
  if(!old.exists())emptyMap() else oldLibraries().filterNot{(id,k)->File(folder,id).let{it.exists()||write(id,k)&&kept(it)==k}}.also{if(it.isEmpty())old.delete()}
 }.also{left=it}
 private fun oldLibraries():Map<String,KeptLibrary> =runCatching{
  val json=JSONObject(old.readText())
  val version=json.optInt("version")
  val hosts=if(version==1||version==2)json.getJSONObject("hosts") else JSONObject()
  hosts.keys().asSequence().associateWith{id->
   if(version==1)KeptLibrary(hosts.getString(id),null)
   else hosts.getJSONObject(id).let{KeptLibrary(it.getString("body"),it.optString("etag").ifEmpty{null})}
  }
 }.getOrDefault(emptyMap())

 private companion object {const val VERSION=3;const val TMP=".tmp"}
}

/** A host's last library body and its ETag; null when it sent none, or the file was from before ETags. */
data class KeptLibrary(val body:String,val etag:String?)

/**
 * The hosts' views at start, before any host answered: each paired host with the games kept
 * from its last answer and their ETag. Nothing is shown running or busy until the host answers;
 * [confirm] gets the kept games and busy as sent, for a first answer of 304 that confirms them.
 */
fun keptViews(hosts:List<PairedHost>,kept:Map<String,KeptLibrary>,confirm:(String,Pair<List<Game>,Boolean>)->Unit={_,_->}):List<HostView> = hosts.map{h->
 val k=kept[h.id]
 val parsed=k?.let{runCatching{parseLibrary(h.id,it.body)}.getOrNull()}
 if(parsed!=null&&k.etag!=null)confirm(h.id,parsed)
 HostView(h,games=parsed?.first.orEmpty().map{if(it.isPlaying)it.copy(running=false,playedOnHost=false) else it},etag=k?.etag.takeIf{parsed!=null},libraryKnown=parsed!=null)
}
