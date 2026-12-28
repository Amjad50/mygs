package app.mygs.core.library

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.mygs.receiver.MygsFeatureClient
import app.mygs.receiver.FeatureResponse
import app.mygs.core.group.manualEndpoint
import app.mygs.core.settings.ClientSettings
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong
import app.mygs.core.hosts.*
import app.mygs.receiver.Native
import app.mygs.core.settings.AppLanguage

enum class HostStatus { CHECKING, ONLINE, OFFLINE, REMOVED }

/** A wake's result describes the status it saw: it goes when the status changes, unless a wake is running. */
internal fun keepsWakeStatus(before:HostStatus,after:HostStatus,wake:String?)=before==after||wake==WAKING

/** A host and what the library knows of it. When it last answered is kept apart ([LibraryModel.lastContact]): an answer that changes nothing redraws nothing. */
data class HostView(val host:PairedHost,val status:HostStatus=HostStatus.CHECKING,val games:List<Game> = emptyList(),val etag:String?=null,val busy:Boolean=false,val jobs:List<GameJob> = emptyList(),val libraryKnown:Boolean=false,
 /** The last read of its jobs failed while Downloads or a download asked for them. */
 val jobsFailed:Boolean=false){
 /** It answers, its jobs too: Downloads can act on them. */
 val answers get()=status==HostStatus.ONLINE&&!jobsFailed
}

/** The one status word of a member host, as on the desktop's Devices: Online when it answered within 90 s ([lastContact], unix ms, 0 before), else Offline; Removed when it refused this device. */
fun trustState(v:HostView,lastContact:Long,now:Long)=when {
 v.status==HostStatus.REMOVED->"Removed"
 seenRecently(lastContact,now)->"Online"
 v.status==HostStatus.CHECKING->"Checking"
 else->"Offline"
}

/**
 * A host's view when the member hosts are read again. New: a fresh one. Moved: what it had, asked
 * for in full at the new address, so its titles keep their keys and the open game page and the
 * focused tile stay.
 */
fun carried(old:HostView?,h:PairedHost):HostView {
 if(old==null)return HostView(h)
 // The group's status does not say whether a host is quiet while it streams: what the host last said stays.
 val next=h.copy(quiet=h.quiet?:old.host.quiet)
 return if(old.host.address!=h.address)old.copy(host=next,etag=null) else old.copy(host=next)
}

/** Installed before Not installed, then by name; running first of all; a family's titles after its first one in the same group. */
fun mergeTitles(views:List<HostView>,previous:List<Title> = emptyList(),now:List<NowPlaying>?=null):List<Title> {
 // Each title's sort values once, not at every comparison.
 class Row(val t:Title){val group=Triple(t.running,t.ready,t.installed);val name=t.name.lowercase()}
 return buildTitles(withNowPlaying(views.flatMap{it.games},now),previous).map(::Row)
  .sortedWith(compareBy({!it.group.first},{!it.group.second},{!it.group.third},{it.name})).familiesTogether({it.t.family},{it.group}).map{it.t}
}

/**
 * The paired hosts and their libraries. Polls each host every [POLL_MS] while the launcher is
 * visible and stops completely while a game plays ([pause]); an unchanged library costs one
 * conditional request.
 */
class LibraryModel(
 /** The member hosts, from the group status. */
 private val members:()->List<PairedHost>,
 /** Runs a block under a Wi-Fi multicast lock (to find a host that moved). */
 private val multicast:(()->Unit)->Unit,
 private val ui:(()->Unit)->Unit,
 /** The libraries kept from the last run: drawn at once, replaced by each host's answer. */
 private val kept:LibrarySnapshot?=null,
 /** One feature request (host, request JSON); null uses the native client. Tests pass a fake. */
 private val call:((PairedHost,String)->FeatureResponse?)?=null,
 private val locateCall:(String,String,ByteArray,Long)->String={address,hints,certificate,timeout->
  Native.locate(address,hints,certificate,timeout)
 },
 deferKept:Boolean=false,
 private val deferHosts:Boolean=false,
 /** Where titles are published after a merge on a worker (the apps: their lifecycle); null merges in place. The first titles, of the kept libraries, are always there at once. */
 private val mergeScope:CoroutineScope?=null,
 /** Polls may run before their results may change the startup rows. */
 private val pollUi:(()->Unit)->Unit=ui,
 private val clientSettings:ClientSettings?=null,
) {
 /** Each host's kept games and busy as the host sent them, until its first answer: a 304 confirms them, running included. */
 private val confirmable=java.util.concurrent.ConcurrentHashMap<String,Pair<List<Game>,Boolean>>()
 /** Where a host answered after it moved, until its hints say so (each connection records it). */
 private val moved=java.util.concurrent.ConcurrentHashMap<String,String>()
 private fun paired()=members().map{h->moved[h.id]?.let{h.copy(address=it)}?:h}
 var views by mutableStateOf(if(deferHosts)emptyList() else keptViews(paired(),if(deferKept)emptyMap() else kept?.read().orEmpty()){id,sent->confirmable[id]=sent});private set
 var titles by mutableStateOf(mergeTitles(views));private set
 var titlesPending by mutableStateOf(false);private set
 private var titleMerge:Job?=null

 val playFirst get()=clientSettings?.playFirst.orEmpty()
 fun rememberVariant(title:Title,game:Game){clientSettings?.rememberVariant(title,game)}

 private fun prunePlayFirst(){
  if(!titlesPending&&playFirst.isNotEmpty()&&views.all{it.status==HostStatus.ONLINE&&it.libraryKnown})
   clientSettings?.prunePlayFirst(titles)
 }

 /** TV startup reads and merges the snapshot on a worker. Publish only to hosts whose own answer has not come yet. */
 suspend fun restoreKept(){
  val before=views
  if(frozen||before.isEmpty()&&!deferHosts)return
  val previous=titles
  val now=nowPlaying
  val confirmations=mutableMapOf<String,Pair<List<Game>,Boolean>>()
  val (restored,merged)=withContext(Dispatchers.IO){
   val paired=if(deferHosts&&before.isEmpty()){
    android.os.Trace.beginSection("MygsStart.hosts")
    try{paired()}finally{android.os.Trace.endSection()}
   }else before.map{it.host}
   android.os.Trace.beginSection("MygsStart.snapshot")
   try{
    val restored=keptViews(paired,kept?.read().orEmpty()){id,sent->confirmations[id]=sent}
    restored to mergeTitles(restored,previous,now)
   }finally{android.os.Trace.endSection()}
  }
  if(frozen)return
  if(views===before){
   confirmable.putAll(confirmations)
   titleMerge?.cancel()
   views=restored;titles=merged;titlesPending=false
  }else{
   // The hosts changed meanwhile, as when the group's status came. One that has not said what it holds gets what was kept.
   val byId=restored.associateBy{it.host.id}
   views=views.map{view->
    val old=byId[view.host.id]?.takeIf{!view.libraryKnown&&view.status!=HostStatus.REMOVED}?:return@map view
    confirmations[view.host.id]?.let{confirmable[view.host.id]=it}
    carried(old,view.host).copy(status=view.status,jobs=view.jobs,jobsFailed=view.jobsFailed)
   }
   rebuildTitles()
  }
 }

 private fun rebuildTitles(){
  val next=views
  val previous=titles
  val scope=mergeScope
  val now=nowPlaying
  if(scope==null){titles=mergeTitles(next,previous,now);prunePlayFirst();return}
  // A newer change cancels publication even if the old worker is still sorting.
  titleMerge?.cancel()
  titlesPending=true
  titleMerge=scope.launch{
   titles=withContext(Dispatchers.Default){
    android.os.Trace.beginSection("MygsLibrary.update")
    try{mergeTitles(next,previous,now)}finally{android.os.Trace.endSection()}
   }
   titlesPending=false
   prunePlayFirst()
  }
 }
 private val created=System.nanoTime()
 /** One line per host for its first answer of this run: where a slow start's time went. */
 private val firstAnswer=java.util.Collections.newSetFromMap(java.util.concurrent.ConcurrentHashMap<String,Boolean>())
 private fun timing(id:String,what:String){
  if(firstAnswer.add(id))android.util.Log.i("MygsStart","library host=${id.take(8)} first=$what after_ms=${(System.nanoTime()-created)/1_000_000} kept_titles=${titles.size}")
 }
 /**
  * Hosts are asked side by side: one that is slow or offline does not hold the others back. The poll loop and Wake run here too, so [work] stays free for short requests.
  * At background priority, named for traces: parsing a host's list never takes the CPU from the UI thread.
  */
 private val polls:ExecutorService=Executors.newCachedThreadPool{task->Thread({
  runCatching{android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND)}
  task.run()
 },"MygsLibraryPoll")}
 /** Hosts with a library poll of this run ([epoch]) going: the loop skips them, so each host keeps its own pace. One left from before a pause holds nothing back. */
 private val polling=java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
 private val latestPolls=java.util.concurrent.ConcurrentHashMap<String,Any>()
 private val clients=mutableMapOf<String,MygsFeatureClient>()
 private val work:ExecutorService=Executors.newFixedThreadPool(3)
 private val requestIds=AtomicLong(System.nanoTime() and 0xffffffffL)
 private val epoch=AtomicLong()
 private val timer=Executors.newSingleThreadScheduledExecutor()
 val wakeStatus=mutableStateMapOf<String,String>()
 private val checkedStatus=java.util.concurrent.ConcurrentHashMap<String,Long>()

 fun canWake(id:String)=views.any{it.host.id==id&&it.status!=HostStatus.REMOVED&&it.host.wake?.isNotEmpty()==true}
 /** It is offline and can be woken: Wake is what it offers. */
 fun wakes(id:String)=offline(id)&&canWake(id)

 fun wakeHost(id:String) {
  val host=host(id)?.takeIf{canWake(id)}?:return
  if(wakeStatus[id]==WAKING)return
  wakeStatus[id]=WAKING
  val finished=java.util.concurrent.atomic.AtomicBoolean()
  fun finish(online:Boolean) {
   if(!finished.compareAndSet(false,true))return
   ui{
    wakeStatus[id]=if(online)"Online" else "${host.name} did not wake up"
    if(online)refresh()
   }
  }
  val timeout=timer.schedule({finish(false)},60,java.util.concurrent.TimeUnit.SECONDS)
  // Up to a minute of checks: on its own thread, not one of the three [work] threads.
  runCatching{polls.execute{runCatching wake@{
   try {
    if(finished.get())return@wake
    sendWake(host.wake.orEmpty(),host.address)
    while(!finished.get()){
     val current=paired().firstOrNull{it.id==id}?:break
     val reply=readStatus(current)
     if(reply?.optBoolean("ok")==true){
      rememberStatus(current,reply)
      update(id,System.currentTimeMillis()){it.copy(status=HostStatus.ONLINE)}
      finish(true)
      return@wake
     }
     if(reply?.optString("code") in REFUSED)break
     // A sleeping host can wake with another DHCP address.
     findMoved(current,force=true,stopped=finished::get)?.let{endpoint->
      moved[id]=endpoint
      synchronized(this){clients.remove(id)?.close()}
      finish(true)
      ui{reload();refresh()}
      return@wake
     }
     Thread.sleep(1000)
    }
   }finally{finish(false);timeout.cancel(false)}
  }}}
 }

 private fun readStatus(host:PairedHost):JSONObject?=runCatching{
  JSONObject(Native.check(host.address,host.certificate))
 }.getOrNull()

 /** What the host reports of itself beyond its hints (the native check keeps those). */
 private fun rememberStatus(host:PairedHost,reply:JSONObject,current:()->Boolean={true},post:(()->Unit)->Unit=ui){
  if(!reply.optBoolean("ok"))return
  val quiet=reply.opt("quiet_while_streaming") as? Boolean?:return
  update(host.id,current=current,post=post){view->if(view.host.address==host.address&&view.host.quiet!=quiet)view.copy(host=view.host.copy(quiet=quiet)) else view}
 }

 private fun refreshStatus(host:PairedHost,now:Long,current:()->Boolean){
  val key=host.id
  val recent=checkedStatus.putIfAbsent(key,now)
  if(recent!=null&&(now-recent<60_000L||!checkedStatus.replace(key,recent,now)))return
  readStatus(host)?.let{if(current())rememberStatus(host,it,current,pollUi)}
 }
 @Volatile private var running=false

 fun online(hostId:String)=views.firstOrNull{it.host.id==hostId}?.status==HostStatus.ONLINE
 /** Known offline: not while the first check is still running. */
 fun offline(hostId:String)=views.firstOrNull{it.host.id==hostId}?.status==HostStatus.OFFLINE
 fun host(id:String)=views.firstOrNull{it.host.id==id}?.host
 fun jobs(id:String)=views.firstOrNull{it.host.id==id}?.jobs.orEmpty()
 /** When each host last answered (unix ms), for Devices' Online word; only Devices reads it, so a poll that changes nothing else redraws no tile. */
 val lastContact=mutableStateMapOf<String,Long>()

 /** Each host's own jobs (moves, uploads, tools) beside those of its games ([HostView.jobs]). Apart from [views]: only Downloads lists them, so their progress sorts no shelf and redraws no Home. */
 val background=mutableStateMapOf<String,List<GameJob>>()
 /** What Downloads lists of [v]'s host. */
 fun listed(v:HostView)=v.jobs+background[v.host.id].orEmpty()

 /** Downloads screens in front ([followJobs]), counted on the UI thread. */
 @Volatile private var following=0
 /** Downloads is in front: the jobs of every host that answers are read at once and then every [JOBS_READ_MS], until this is cancelled. [tick] gets the time (unix ms) at each. */
 suspend fun followJobs(tick:(Long)->Unit){
  if(frozen)return
  following++
  try{
   if(running)rounds(epoch.get(),::readJobs)
   while(true){tick(System.currentTimeMillis());delay(JOBS_READ_MS)}
  }finally{following--}
 }
 /** The action asked of a job (host id, job id) that its host has not answered: its buttons wait. */
 val jobAsked=mutableStateMapOf<Pair<String,String>,String>()
 /**
  * Pauses, resumes or cancels [job] ([action]), from the UI thread; [refused] when that did not happen. The host's list as it is
  * then shows before the buttons are free, which would else offer the same action until the next read.
  */
 fun controlJob(hostId:String,job:GameJob,action:String,refused:()->Unit){
  val key=hostId to job.id
  if(frozen||key in jobAsked)return
  val (path,body)=jobActionRequest(job,action)?.takeIf{action in jobActions(job)}?:return refused()
  val started=epoch.get()
  jobAsked[key]=action
  submit{
   var ok=false
   try{
    ok=feature(hostId,"POST",path,body)?.status==200
    if(ok)views.firstOrNull{it.host.id==hostId}?.let{view->
     // A read that began before it may still list the job as it was.
     val current=turn(view,started)
     askJobs(hostId)?.let(::jobsOf)?.let{if(current())showJobs(hostId,it,current)}
    }
   }finally{ui{jobAsked.remove(key);if(!ok)refused()}}
   // The games may have changed with it, and the read above took the place of any on its way.
   if(ok)poll(hostId,started)
  }
 }

 /** A pinned, authenticated feature client for [hostId]; created once and reused while the library runs.
  * Paused (a stream plays, or the app is stopped) it serves one call, so its connection does not stay open. */
 @Synchronized fun client(hostId:String):MygsFeatureClient? {
  clients[hostId]?.let{return it}
  val h=views.firstOrNull{it.host.id==hostId}?.host?:return null
  return MygsFeatureClient(h.address,h.certificate).also{if(running)clients[hostId]=it}
 }
 @Synchronized private fun kept(hostId:String,client:MygsFeatureClient)=clients[hostId]===client
 /** Optional receiver update check after a successful paired contact, on the UI thread. */
 var updateContact:((PairedHost,Boolean)->Unit)?=null
 /** Posts one notice on the UI thread (host id, a key for it, its text): a finished uninstall. */
 var notify:((String,String,String)->Unit)?=null
 private val finishes=JobFinishes()
 /** Uninstalls asked from this device ("<host>|<game id>"), until their job finishes or the host refuses. */
 private val uninstallAsked=java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
 private var askedRevision by mutableStateOf(0)
 /** Whether this device asked to uninstall [game] and its job has not finished; read on the UI thread, recomposes on change. */
 fun uninstallAsked(game:Game):Boolean{askedRevision;return "${game.hostId}|${game.id}" in uninstallAsked}
 /** The job a copy's cover shows: its [listed] job, or an uninstall asked here that its host has not listed yet. */
 fun coverJob(game:Game,listed:GameJob?=jobFor(game,jobs(game.hostId))):GameJob?=listed
  ?:if(uninstallAsked(game)&&game.installed)GameJob("uninstall",game.store.orEmpty(),"","queued","","","",null,0.0,0) else null
 /** This device asked to uninstall [game] (UI thread). */
 fun askUninstall(game:Game){if(uninstallAsked.add("${game.hostId}|${game.id}"))askedRevision++}
 /** The uninstall of [game] ended or was refused (UI thread). */
 fun uninstallAskEnded(game:Game){if(uninstallAsked.remove("${game.hostId}|${game.id}"))askedRevision++}
 /** GET or POST one feature route; blocking, off the UI thread. */
 fun feature(hostId:String,method:String,path:String,body:JSONObject?=null,etag:String?=null):FeatureResponse? {
  val request=JSONObject().put("request_id",requestIds.incrementAndGet()).put("method",method).put("path",path)
   .put("body",body?:AppLanguage.pageBody(method,path)?:JSONObject.NULL).put("if_none_match",etag?:JSONObject.NULL)
  call?.let{c->return host(hostId)?.let{h->runCatching{c(h,request.toString())}.getOrNull()}}
  val client=client(hostId)?:return null
  try{return runCatching{client.feature(request.toString())}.getOrNull()}finally{if(!kept(hostId,client))client.close()}
 }
 fun submit(block:()->Unit){if(!work.isShutdown)runCatching{work.execute{runCatching(block)}}}

 fun reload(paired:List<PairedHost> = paired()){
  val before=views
  val known=before.associateBy{it.host.id}
  views=paired.map{h->
   val old=known[h.id]
   // New or moved: a client for the new address.
   if(old==null||old.host.address!=h.address)synchronized(this){clients.remove(h.id)?.close()}
   carried(old,h)
  }
  latestPolls.keys.retainAll(views.map{it.host.id}.toSet())
  if(before.size!=views.size||before.indices.any{before[it].games!==views[it].games})rebuildTitles()
 }
 /**
  * Changes host [id]'s view on the UI thread; [contact] (unix ms) is when it answered. A change that
  * leaves the view equal writes nothing, an equal games list keeps its instance, and titles are
  * merged again only when a games list changed: a quiet poll redraws nothing.
  */
 private fun update(id:String,contact:Long=0,current:()->Boolean={true},post:(()->Unit)->Unit=ui,change:(HostView)->HostView){post{
  if(!current())return@post
  if(contact>0)lastContact[id]=contact
  android.os.Trace.beginSection("MygsLibrary.update")
  try {
   val started=System.nanoTime()
   var changed=false;var games=false;var confirmed=false
   val next=views.map{old->
    if(old.host.id!=id)return@map old
    var new=change(old)
    if(new.games!==old.games&&new.games==old.games)new=new.copy(games=old.games)
    if(!keepsWakeStatus(old.status,new.status,wakeStatus[id]))wakeStatus.remove(id)
    changed=new!=old;games=new.games!==old.games
    confirmed=new.status==HostStatus.ONLINE&&new.libraryKnown&&(old.status!=new.status||!old.libraryKnown)
    if(changed)new else old
   }
   if(!changed)return@post
   views=next
   if(games)rebuildTitles() else if(confirmed)prunePlayFirst()
   android.util.Log.d("MygsLibrary","update host=${id.take(8)} titles=$games ms=${(System.nanoTime()-started)/1_000_000}")
  }finally{android.os.Trace.endSection()}
 }}

 /**
  * Marks every copy of [title] as a favorite or hidden (one of the two, or not) on the host
  * that has it (`PUT /mygs/v1/games/<id>/marks`). Shown at once; a copy whose host refuses goes
  * back. A host from before marks is not asked, nor one known to be offline: its answer would be
  * a connection timeout. When the mark does not hold on the title ([markBlockers]), [failed] is
  * called once, on the UI thread, with the names of the hosts that keep it from holding.
  */
 fun mark(title:Title,favorite:Boolean?=null,hidden:Boolean?=null,failed:(String)->Unit){
  val on=favorite?:hidden?:return
  val copies=if(frozen)title.copies else markAsked(title.copies,::online)
  fun report(saved:List<Game>){
   val who=markBlockers(title.copies,saved,on){if(favorite!=null)it.favorite else it.hidden}
   if(who.isNotEmpty())failed(who.joinToString(" and "){host(it)?.name?:"The host"})
  }
  if(copies.isEmpty())return report(copies)
  fun set(c:Game,to:Game)=update(c.hostId){v->v.copy(games=v.games.map{if(it.id==c.id)it.copy(favorite=to.favorite,hidden=to.hidden) else it})}
  val body=JSONObject().apply{favorite?.let{put("favorite",it)};hidden?.let{put("hidden",it)}}
  copies.forEach{c->set(c,c.copy(favorite=favorite?:c.favorite,hidden=hidden?:c.hidden))}
  if(frozen)return
  submit{
   val refused=copies.filter{c->feature(c.hostId,"PUT","/mygs/v1/games/${c.id}/marks",body)?.status!=200}
   refused.forEach{set(it,it)}
   ui{report(copies-refused.toSet())}
   // The hosts' own word, also when a poll that started earlier answered meanwhile.
   copies.map{it.hostId}.distinct().forEach(::poll)
  }
 }

 /** [game]'s page was opened ([OpenedGame]): its host is told, once and in the background. An older host refuses it, and nothing depends on the answer. */
 fun opened(game:Game)=tellPage(game,"POST")
 /** [game]'s page was closed, and not to play it: the host gets the game played last ready again sooner. An older host refuses it. */
 fun left(game:Game)=tellPage(game,"DELETE")
 /** Sent one after the other: a page opened and closed at once must not be heard as closed and opened. */
 private val pageNews=ArrayDeque<Pair<Game,String>>();private var tellingPages=false
 private fun tellPage(game:Game,method:String){
  if(frozen)return
  synchronized(pageNews){pageNews.addLast(game to method);if(tellingPages)return;tellingPages=true}
  submit{while(true){
   val (g,m)=synchronized(pageNews){pageNews.removeFirstOrNull().also{if(it==null)tellingPages=false}}?:break
   runCatching{feature(g.hostId,m,openedPath(g))}
  }}
 }

 private val seenGames=SeenGames()
 /**
  * The owner looked at [title]: its New mark goes at once, and each host with a marked copy
  * is told (`POST /mygs/v1/games/<id>/seen`). No ETag is kept meanwhile, so the next answer is a full list that settles it.
  */
 fun seen(title:Title){
  val marked=title.copies.filter{seenPath(it)!=null}
  if(marked.isEmpty())return
  marked.forEach{c->seenGames.seen(c.hostId,c.id);update(c.hostId){v->v.copy(games=seenGames.shown(c.hostId,v.games),etag=null)}}
  // Not taken (host offline): the mark comes back instead of hiding here while every poll fetches the full list.
  if(!frozen)submit{marked.forEach{c->if(feature(c.hostId,"POST",seenPath(c)!!)?.status!=204){seenGames.failed(c.hostId,c.id);update(c.hostId){it.copy(etag=null)}}}}
 }

 /** The typed code of the last refused install, read by the caller's [install] `done(false)`; null otherwise. */
 @Volatile var installRefusal:String?=null
 /** What a Download waits for: how to answer the page that asked last. */
 private class Install(val body:JSONObject,val launcher:String?,val asked:(LauncherNeeded)->Unit,val done:(Boolean)->Unit)
 /** The Downloads on their way, one a copy: pressed again on a page opened anew, the same request answers that page. */
 private val installs=java.util.concurrent.ConcurrentHashMap<String,Install>()
 /**
  * Asks [game]'s host to install it (`POST /mygs/v1/jobs/install`); [done] runs on the UI thread with whether it started. [launcher] answers the host's missing-launcher question, which [asked] gets instead of [done] when the host asks it.
  * While the store's support is still loading there it is no failure: the host, which waits some seconds itself, is asked again, up to
  * [SUPPORT_ASKS] times. A stream or the app's leaving, which close its connection, only hold it up.
  */
 fun install(game:Game,launcher:String?=null,asked:(LauncherNeeded)->Unit={},done:(Boolean)->Unit){
  val body=storeGame(game)
  if(launcher!=null)body.put("launcher",launcher)
  if(installs.put(game.copyKey,Install(body,launcher,asked,done))!=null)return
  val known=jobs(game.hostId).mapTo(HashSet()){it.id}
  waiting{askInstall(game,known,SUPPORT_ASKS,cut=false)}
 }
 /**
  * [cut]: the app was away since the first request, which may have lost its connection though its host took it. Then the jobs are
  * read first: one that is not among [known], those from before Download was pressed, answers it, and nothing is asked twice.
  */
 private fun askInstall(game:Game,known:Set<String>,left:Int,cut:Boolean){
  val sent=installs[game.copyKey]?:return
  /** Whether the host lists such a job, however it ended; null when it does not answer. A save's upload is of the same game, but no Download. */
  fun took()=askJobs(game.hostId)?.let{jobsOf(it).orEmpty().any{job->job.id !in known&&job.category!=BACKGROUND&&job.kind!="uninstall"&&jobMatches(job,game)}}
  fun again(lost:Boolean)=later{away->askInstall(game,known,left-1,cut||lost||away)}
  // Just back, the network may still be on its way: until a poll finds the host offline.
  fun returning()=cut&&left>0&&online(game.hostId)
  val before=if(cut)took() else false
  if(before==null&&returning())return again(true)
  if(before==true)return installed(game,sent,null,true)
  fun address()=paired().firstOrNull{it.id==game.hostId}?.address
  val started=epoch.get();val asked=address()
  val reply=feature(game.hostId,"POST","/mygs/v1/jobs/install",sent.body)
  val lost=reply==null&&(epoch.get()!=started||address()!=asked||returning())
  if(left>0&&(lost||reply?.status==409&&reply.json()?.optString("error")=="store-support-required"))return again(lost)
  // Refused: the first request may only now have become a job.
  installed(game,sent,reply,reply?.status==200||cut&&took()==true)
 }
 /** Tells the page that asked last how [game]'s Download ended: [taken], or what the host's [reply] says. */
 private fun installed(game:Game,sent:Install,reply:FeatureResponse?,taken:Boolean){
  val to=installs.remove(game.copyKey)?:return
  // Pressed again with another answer about the launcher as this one ended: that is a request of its own.
  if(!taken&&to.launcher!=sent.launcher)return install(game,to.launcher,to.asked,to.done)
  installRefusal=reply?.takeIf{it.status==403||it.status==409}?.json()?.optString("error")
  val question=reply?.takeIf{it.status==409}?.json()?.let{e->launcherNeeded(JSONObject().put("code",e.optString("error")).put("launcher",e.optJSONObject("launcher")))}
  if(question!=null&&to.launcher==null)ui{to.asked(question)}
  else ui{to.done(taken)}
  // The new job shows on the page and its cover now, not at the next poll.
  if(taken)poll(game.hostId)
 }
 /** A host holds these requests for seconds: they have their own threads, and leave most of the few it takes at once to short ones. */
 private val asking=Executors.newFixedThreadPool(2)
 private fun waiting(block:()->Unit){runCatching{asking.execute{runCatching(block)}}}
 /** What [later] found the app away or a stream playing for: [resume] runs it. */
 private val held=ArrayDeque<()->Unit>()
 /** Runs [block] in a second, or once the library is read again: then with true. */
 private fun later(block:(Boolean)->Unit){
  runCatching{timer.schedule({if(synchronized(held){running.also{if(!it)held.addLast{block(true)}}})waiting{block(false)}},1,java.util.concurrent.TimeUnit.SECONDS)}
 }
 private fun releaseHeld()=synchronized(held){held.toList().also{held.clear()}}.forEach(::waiting)

 /** Debug preview only: fixed hosts and games, no network. */
 var frozen=false
 fun preview(fixed:List<HostView>){titleMerge?.cancel();frozen=true;views=fixed;titles=mergeTitles(fixed);titlesPending=false}
 fun resume(){if(running||frozen)return;running=true;libraryAsked.clear();val e=epoch.incrementAndGet();releaseHeld();submit{kept?.keep(paired().map{it.id}.toSet())};loop(e);nowPlayingLoop(e)}

 /** The group's now-playing table (UI thread); null until a host served it, or when none of the online hosts serves it. */
 var nowPlaying by mutableStateOf<List<NowPlaying>?>(null);private set
 /** Debug preview only: a fixed table. */
 fun previewNowPlaying(table:List<NowPlaying>?){nowPlaying=table;titles=mergeTitles(views,titles,table)}
 private fun publishNowPlaying(e:Long,table:List<NowPlaying>?)=pollUi{
  if(epoch.get()==e&&nowPlaying!=table){nowPlaying=table;rebuildTitles()}
 }

 /**
  * One long poll against one online member host, which serves the whole group's table: it answers at once when the
  * table changed, else after up to 15 s with 304. A host that fails is left for another; one that does not serve the
  * route (an older host) is not asked again this run. Stops with [pause].
  */
 private fun nowPlayingLoop(e:Long){
  runCatching{polls.execute{runCatching{
   var last:String?=null;var etag:String?=null
   // What is shown: a table equal to it is not posted again. A woken loop starts from what the last one left, so it can clear it.
   var posted:List<NowPlaying>?=nowPlaying
   fun post(table:List<NowPlaying>?){if(table!=posted){posted=table;publishNowPlaying(e,table)}}
   // A host that stops answering: what it said last no longer stands, and the hosts' own running flags show what plays.
   fun lost(id:String,why:String){if(posted!=null)android.util.Log.i("MygsLibrary","now playing from ${id.take(8)} lost: $why");post(null)}
   val refused=mutableSetOf<String>()
   while(running&&epoch.get()==e){
    val online=views.filter{it.status==HostStatus.ONLINE}.map{it.host.id}
    val id=nowPlayingHost(online,last,refused)
    if(id==null){
     // No online host serves it: the hosts' own running flags show what plays.
     post(null);etag=null;last=null
     Thread.sleep(if(online.isEmpty())2_000L else 10_000L);continue
    }
    if(id!=last){etag=null;last=id}
    val reply=feature(id,"GET",NOW_PLAYING,etag=etag)
    if(!running||epoch.get()!=e)break
    when(reply?.status){
     200->runCatching{parseNowPlaying(reply.text)}.onSuccess{etag=reply.etag;post(it)}
      .onFailure{etag=null;Thread.sleep(1_000L)}
     304->{}
     null->{lost(id,"no answer");last=null;etag=null;Thread.sleep(1_000L)}
     else->{
      // A host that does not serve the route is not asked again this run; another may.
      if(reply?.status?.let(::refusesNowPlaying)==true)refused+=id else{lost(id,"status ${reply?.status}");Thread.sleep(1_000L)}
      last=null;etag=null
     }
    }
   }
  }}}
 }
 /** Back from the background: drops the connections a host restart or a network change may have left dead, and asks again at once. */
 fun wake(){if(frozen)return;if(running){running=false;epoch.incrementAndGet();closeClients()};resume()}
 /** Stops polling and closes every connection: used while a game plays. */
 fun pause(){running=false;epoch.incrementAndGet();closeClients();closedGames.clear()}
 private val closedGames=ClosedGames()
 /**
  * The user closed the game on host [id] from this device: it shows as not running at once ([ClosedGames]), also in
  * answers the host gives while it is still closing it. No ETag is kept meanwhile, so the next answer is a full list.
  */
 fun closed(id:String){closedGames.closed(id);update(id){it.copy(games=ClosedGames.notRunning(it.games),etag=null)}}
 /** The host did not close it: what it runs is read again and shown as it is. */
 fun closeFailed(id:String){closedGames.failed(id);update(id){it.copy(etag=null)};refreshHost(id)}
 @Synchronized private fun closeClients(){clients.values.forEach{runCatching{it.close()}};clients.clear()}
 fun refresh(){views.forEach{v->refreshHost(v.host.id)}}
 fun refreshHost(id:String)=submit{poll(id)}

 private fun loop(e:Long){
  runCatching{polls.execute{runCatching{
   while(running&&epoch.get()==e){
    rounds(e,::round)
    // A download or update in progress is followed every few seconds, as its cover shows a percent.
    // Read while waiting: the answers of this round arrive after it started.
    // A host whose last download just ended keeps its own ten seconds, counted from its last library.
    // Downloads in front reads the jobs itself, between the rounds.
    fun due(slept:Long)=slept>=(if(following>0)POLL_MS else pollInterval(views))||slept>=ACTIVE_POLL_MS&&views.any{it.status==HostStatus.ONLINE&&libraryAge(it.host.id)>=POLL_MS}
    var slept=0L
    while(running&&epoch.get()==e&&!due(slept)){
     Thread.sleep(250);slept+=250
     if(following>0&&slept%JOBS_READ_MS==0L&&!due(slept))rounds(e,::readJobs)
    }
   }
  }}}
 }
 /** Starts [read] for each host. Not joined: one still answering (or timing out) is skipped, the others are asked on time. */
 private fun rounds(e:Long,read:(String,Long)->Unit)=views.forEach{v->
  val id=v.host.id
  val mine="$id#$e"
  if(polling.add(mine)&&runCatching{polls.execute{try{runCatching{read(id,e)}}finally{polling.remove(mine)}}}.isFailure)polling.remove(mine)
 }
 /** Takes [view]'s host's turn: what an older read of it still brings shows no more. The result says whether the turn, this run and the address still stand. */
 private fun turn(view:HostView,started:Long):()->Boolean {
  val mine=Any();latestPolls[view.host.id]=mine
  return {latestPolls[view.host.id]===mine&&pollCurrent(view.host,started)}
 }
 /** When the library shown of each host was asked for; none while it is being read, after a failure and after a pause. */
 private val libraryAsked=java.util.concurrent.ConcurrentHashMap<String,Long>()
 /** Its age in ms; 0 when there is none. */
 private fun libraryAge(id:String)=libraryAsked[id]?.let{(System.nanoTime()-it)/1_000_000}?:0L
 /**
  * One round of the loop for a host. While a download moves the rounds come every [ACTIVE_POLL_MS] for its percent: those
  * between read the jobs of the hosts that have one, and nothing of the others. The library is read too when a job began,
  * stopped or changed its state, since the games may have. A full read still on its way is replaced by a full one.
  */
 private fun round(id:String,started:Long){
  val view=views.firstOrNull{it.host.id==id}?:return
  if(!libraryAsked.containsKey(id)||view.etag==null||view.status!=HostStatus.ONLINE||libraryAge(id)>=POLL_MS-ACTIVE_POLL_MS)return poll(id,started)
  if(following==0&&view.jobs.none{it.moving()})return
  readJobs(id,started)
 }
 /** Reads the jobs alone of a host that answers. */
 private fun readJobs(id:String,started:Long){
  val view=views.firstOrNull{it.host.id==id&&it.status==HostStatus.ONLINE}?:return
  val current=turn(view,started)
  // A full read that began meanwhile lost its place to this one.
  if(!libraryAsked.containsKey(id))return poll(id,started)
  val reply=askJobs(id)
  if(!current())return
  val list=reply?.let(::jobsOf)
  if(list==null)update(id,current=current,post=pollUi){it.copy(jobsFailed=true)}
  if(reply==null)return unreachable(view.host,current)
  if(list==null)return
  if(states(list.filter{it.category!=BACKGROUND})!=states(view.jobs))return poll(id,started)
  update(id,System.currentTimeMillis(),current,pollUi){it}
  showJobs(id,list,current)
 }
 private fun states(jobs:List<GameJob>)=jobs.associate{it.id to it.state}

 private fun poll(id:String,started:Long=epoch.get()){
  if(epoch.get()!=started)return
  val view=views.firstOrNull{it.host.id==id}?:return
  if(view.status==HostStatus.REMOVED)return
  libraryAsked.remove(id)
  val current=turn(view,started)
  // Again: an older read may have been shown between the two.
  libraryAsked.remove(id)
  val asked=System.nanoTime()
  val reply=feature(id,"GET","/mygs/v1/library",etag=view.etag)
  // A newer poll, pause, re-pair or address change invalidates this reply.
  if(!current())return
  val now=System.currentTimeMillis()
  fun publish(contact:Long=0,change:(HostView)->HostView)=update(id,contact,current,pollUi){libraryAsked[id]=asked;change(it)}
  when {
   reply==null->{timing(id,"none");return unreachable(view.host,current)}
   // The kept library is current: what it shows running and busy holds too.
   reply.status==304->publish(now){
    val confirmed=confirmable.remove(id)
    if(confirmed==null)it.copy(status=HostStatus.ONLINE,libraryKnown=true)
    else it.copy(status=HostStatus.ONLINE,games=seenGames.shown(id,confirmed.first),busy=confirmed.second,libraryKnown=true)
   }
   reply.status==200->{
    val body=reply.text
    val (games,busy)=runCatching{parseLibrary(id,body)}.getOrElse{return publish(now){it.copy(status=HostStatus.ONLINE)}}
    val shown=seenGames.shown(id,closedGames.shown(id,games))
    publish(now){
     confirmable.remove(id)
     it.copy(status=HostStatus.ONLINE,games=shown,etag=reply.etag.takeIf{shown===games},busy=busy,libraryKnown=true)
    }
    // Shown first: the file is for the next start.
    kept?.put(id,body,reply.etag)
   }
   else->publish(now){it.copy(status=HostStatus.ONLINE)}
  }
  timing(id,reply.status.toString())
  pollUi{if(current())updateContact?.invoke(view.host,view.status!=HostStatus.ONLINE)}
  refreshStatus(view.host,now,current)
  val list=askJobs(id)?.let(::jobsOf)
  if(list!=null&&current())showJobs(id,list,current)
 }
 private fun askJobs(id:String)=feature(id,"GET","/mygs/v1/jobs",JSONObject().put("categories",JSONArray(listOf("downloads","game",BACKGROUND))))
 /** The jobs of a reply, or null when the host did not say. */
 private fun jobsOf(reply:FeatureResponse)=reply.takeIf{it.status==200}?.let{r->runCatching{parseJobs(r.text)}.getOrNull()}
 private fun showJobs(id:String,list:List<GameJob>,current:()->Boolean){
  // Background jobs change no game: they set no pace and their end is no news.
  val (own,jobs)=list.partition{it.category==BACKGROUND}
  pollUi{if(current()&&background[id].orEmpty()!=own)background[id]=own}
  update(id,current=current,post=pollUi){it.copy(jobs=jobs,jobsFailed=false)}
  // A job that finished since the last read changes the games: read the library again now, not at the next poll.
  val games=views.firstOrNull{it.host.id==id}?.games.orEmpty()
  val fresh=finishes.fresh(id,jobs){j->games.any{g->"$id|${g.id}" in uninstallAsked&&jobMatches(j,g)}}
  if(fresh.isEmpty())return
  pollUi{fresh.forEach{j->finishNotice(j)?.let{notify?.invoke(id,"$id:${j.id}",it)}}}
  // The asked mark ends after the library is read again, so Uninstall does not come back for one round trip.
  runCatching{polls.execute{
   runCatching{poll(id)}
   pollUi{fresh.forEach{j->games.filter{g->jobMatches(j,g)}.forEach(::uninstallAskEnded)}}
  }}
 }
 private fun pollCurrent(h:PairedHost,started:Long):Boolean {
  if(epoch.get()!=started)return false
  val current=host(h.id)?:return false
  return current.address==h.address
 }

 private fun removed(id:String,current:()->Boolean)=update(id,current=current,post=pollUi){
  forget(id)
  it.copy(status=HostStatus.REMOVED,games=emptyList(),etag=null)
 }

 /** Not answering: ask the native check for a reason, then look for the host by its names. */
 private fun unreachable(h:PairedHost,current:()->Boolean){
  val status=readStatus(h)
  if(!current())return
  val code=if(status?.optBoolean("ok")==true)"ok" else status?.optString("code")?:"error"
  // Shown as removed until the list is read again; it is no longer saved.
  if(code in REFUSED)return removed(h.id,current)
  if(code=="ok"){status?.let{rememberStatus(h,it,current,pollUi)};return}
  val moved=findMoved(h,stopped={!current()})
  if(moved!=null){
   pollUi{
    if(!current())return@pollUi
    this.moved[h.id]=moved
    reload()
   }
   return
  }
  update(h.id,current=current,post=pollUi){it.copy(status=HostStatus.OFFLINE)}
 }
 /** A host that removed this device: its kept library goes too. */
 private fun forget(id:String){kept?.keep(paired().map{it.id}.toSet()-id)}
 private val finds=FindGate()
 /**
  * Where [h] is now: its stored hints raced with the LAN search ([Native.locate]). Its
  * saved address was just tried by the caller. One search per host at a time, at most one a minute
  * unless [force].
  */
 private fun findMoved(h:PairedHost,force:Boolean=false,stopped:()->Boolean={false},saved:Boolean=false):String? {
  if(!finds.begin(h.id,force))return null
  try {
   val found=locate(h,h.reach,h.names,saved)
   android.util.Log.i("MygsLibrary","find host=${h.id.take(8)} result=${if(found==null)"none" else "hints"}")
   return found?.takeIf{!stopped()}
  }finally{finds.end(h.id)}
 }
 /** [saved]: race the saved address too, so a home answer replaces a saved tunnel one. */
 private fun locate(h:PairedHost,reach:List<String>,names:List<String>,saved:Boolean=false):String? {
  val hints=JSONObject().put("reach",JSONArray(reach.filter{it!=h.address})).put("names",JSONArray(names))
   .put("label",h.name.take(64)).put("port",h.address.substringAfterLast(':').toIntOrNull()?:0)
  var reply:JSONObject?=null
  multicast{reply=runCatching{JSONObject(locateCall(if(saved)h.address else "",hints.toString(),h.certificate,3000))}.getOrNull()}
  return reply?.takeIf{it.optBoolean("ok")}?.optString("address")?.takeIf{manualEndpoint(it)==it&&it!=h.address}
 }
 /** The default network changed: every host is looked for again at once, online ones too, so
  * a device back home moves from a tunnel address to its home one. */
 fun networkChanged(){
  val started=epoch.get()
  if(!running||frozen)return
  finds.clear()
  views.forEach{v->runCatching{polls.submit{runCatching{relocate(v.host.id,started)}}}}
 }
 private fun relocate(id:String,started:Long){
  fun stopped()=epoch.get()!=started
  if(stopped())return
  val h=paired().firstOrNull{it.id==id}?:return
  val moved=findMoved(h,force=true,stopped=::stopped,saved=true)
  if(stopped())return
  if(moved==null){poll(id,started);return}
  ui{
   if(stopped())return@ui
   this.moved[id]=moved
   reload()
   submit{poll(id,started)}
  }
 }
 fun close(){titleMerge?.cancel();pause();timer.shutdownNow();work.shutdownNow();polls.shutdownNow();asking.shutdownNow()}

 companion object {
  const val NOW_PLAYING="/mygs/v1/now-playing"
  private const val BACKGROUND="background"
  const val POLL_MS=10_000L;const val ACTIVE_POLL_MS=3_000L
  /** About ten minutes. */
  private const val SUPPORT_ASKS=70
  /** A host that refuses this device: the group removed it, or the host does not count it a member. */
  val REFUSED=setOf("removed","not-member")
 }
}

/** Every few seconds while a job moves (a paused one can wait for days; an action re-reads jobs itself), else [LibraryModel.POLL_MS]. */
fun pollInterval(views:List<HostView>)=if(views.any{v->v.jobs.any{it.moving()}})LibraryModel.ACTIVE_POLL_MS else LibraryModel.POLL_MS
private fun GameJob.moving()=state in MOVING
private val MOVING=setOf("queued","running","waiting_retry")
