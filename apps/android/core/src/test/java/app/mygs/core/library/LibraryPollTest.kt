package app.mygs.core.library

import app.mygs.core.hosts.PairedHost
import app.mygs.core.settings.FakePrefs
import app.mygs.receiver.FeatureResponse
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/** The library poll against fake hosts: what each answer does to the host, and each host's own pace. */
class LibraryPollTest {
 private fun host(n:Int)=byteArrayOf(n.toByte()).let{PairedHost(it.joinToString(""){b->"%02x".format(b)}.padEnd(64,'0'),"Host $n","10.0.0.$n:48189",it)}
 private fun reply(request:String,status:Int,body:String,etag:String?=null):FeatureResponse {
  val id=JSONObject(request).getLong("request_id");val bytes=body.toByteArray()
  val header=JSONObject().put("request_id",id).put("status",status).put("content_type","application/json").put("length",bytes.size).put("etag",etag?:JSONObject.NULL)
  return FeatureResponse.decode("$header\n".toByteArray()+bytes,id)
 }
 private fun model(vararg hosts:PairedHost,call:(PairedHost,String)->FeatureResponse?):Pair<LibraryModel,List<PairedHost>> {
  val store=hosts.toList()
  // One UI thread, as in the app: updates from several polls do not overwrite each other.
  val main=java.util.concurrent.Executors.newSingleThreadExecutor()
  return LibraryModel({store},{it()},{main.execute(it)},call=call) to store
 }
 private fun waitFor(ms:Long,done:()->Boolean):Boolean {
  val end=System.currentTimeMillis()+ms
  while(System.currentTimeMillis()<end){if(done())return true;Thread.sleep(20)}
  return done()
 }

 /** An older host refuses the route, one that is away does not answer: one request each, no second try, nothing shown. */
 @Test fun an_opened_game_is_told_once_and_a_refusal_changes_nothing(){
  val a=host(1);val requests=java.util.concurrent.CopyOnWriteArrayList<JSONObject>()
  for(answer in listOf<(String)->FeatureResponse?>({reply(it,204,"")},{reply(it,404,"{}")},{reply(it,403,"{}")},{null},{error("gone")})){
   requests.clear()
   val (model,_)=model(a){_,request->requests.add(JSONObject(request));answer(request)}
   try{
    val before=model.views
    model.opened(Game(a.id,"c".repeat(64),"Hades","k",true,true,false,"steam",false))
    assertTrue(waitFor(5000){requests.isNotEmpty()});Thread.sleep(100)
    val sent=requests.single();assertEquals("POST",sent.getString("method"));assertEquals("/mygs/v1/games/${"c".repeat(64)}/opened",sent.getString("path"));assertTrue(sent.isNull("body"))
    assertSame(before,model.views)
   }finally{model.close()}
  }
 }

 @Test fun a_page_opened_and_left_at_once_is_heard_in_that_order(){
  val a=host(1);val heard=java.util.concurrent.CopyOnWriteArrayList<String>()
  // The first answer is slow, and a refusal of the second changes nothing.
  val (model,_)=model(a){_,request->val r=JSONObject(request);if(r.getString("path").endsWith("/opened")){if(heard.isEmpty())Thread.sleep(80);heard+=r.getString("method")};reply(request,if(r.getString("method")=="POST")204 else 403,"")}
  try{
   val game=Game(a.id,"c".repeat(64),"Hades","k",true,true,false,"steam",false)
   repeat(3){model.opened(game);model.left(game)}
   assertTrue(waitFor(5000){heard.size==6});assertEquals(List(3){listOf("POST","DELETE")}.flatten(),heard)
  }finally{model.close()}
 }

 @Test fun install_sends_the_registry_store_and_id_to_the_copys_host(){
  val (a,b)=host(1) to host(2)
  val requests=java.util.concurrent.LinkedBlockingQueue<Pair<String,JSONObject>>()
  val (model,_)=model(a,b){host,request->
   requests.add(host.id to JSONObject(request))
   reply(request,400,"{}")
  }
  val body="""{"games":[{"id":"${"a".repeat(64)}","source":"epicgames","source_id":"catalog-id",
   "store":"epic","install_capabilities":["install"]},{"id":"${"b".repeat(64)}","source":"local"}]}"""
  val (games,_)=parseLibrary(b.id,body)
  val (epic,local)=games
  assertEquals("epicgames",epic.source)
  assertEquals("epic",epic.store)
  assertEquals(listOf("install"),epic.installCapabilities)
  assertNull(local.store)
  assertTrue(local.installCapabilities.isEmpty())
  try {
   for(launcher in listOf(null,LAUNCHER_ADD)){
    model.install(epic,launcher){}
    val (host,request)=checkNotNull(requests.poll(5,TimeUnit.SECONDS))
    assertEquals(b.id,host)
    assertEquals("POST",request.getString("method"))
    assertEquals("/mygs/v1/jobs/install",request.getString("path"))
    val sent=request.getJSONObject("body")
    assertEquals("epic",sent.getString("store"))
    assertEquals("catalog-id",sent.getString("id"))
    val keys=sent.keys().asSequence().toSet()
    if(launcher==null)assertEquals(setOf("store","id"),keys)
    else {
     assertEquals(setOf("store","id","launcher"),keys)
     assertEquals(launcher,sent.getString("launcher"))
    }
   }
  }finally{model.close()}
 }

 @Test fun a_download_is_asked_again_while_the_stores_support_loads_and_only_its_end_is_told(){
  val a=host(1);val asks=AtomicInteger();val told=java.util.concurrent.LinkedBlockingQueue<Boolean>()
  val end=AtomicInteger(200)
  val (model,_)=model(a){_,request->when(JSONObject(request).getString("path")){
   "/mygs/v1/jobs/install"->if(asks.incrementAndGet()%2==1)reply(request,409,"""{"error":"store-support-required"}""") else reply(request,end.get(),"""{"error":"install-refused"}""")
   "/mygs/v1/library"->reply(request,200,"""{"games":[]}""")
   // It cannot list its jobs: that holds nothing up.
   "/mygs/v1/jobs"->reply(request,500,"{}")
   else->null
  }}
  val game=Game(a.id,"c".repeat(64),"Hades","k",false,false,false,"steam",false,"1145360")
  try{
   model.resume()
   model.install(game){told.add(it)}
   assertEquals("queued once the support is there",true,told.poll(5,TimeUnit.SECONDS));assertEquals(2,asks.get())
   end.set(409)
   model.install(game){told.add(it)}
   assertEquals("another refusal is one",false,told.poll(5,TimeUnit.SECONDS));assertEquals(4,asks.get())
   assertEquals("its code is kept for the page's words","install-refused",model.installRefusal)
   // Pressed again from a page opened anew: one request goes on, and that page hears of it.
   end.set(200)
   model.install(game){told.add(false)}
   assertTrue(waitFor(5000){asks.get()==5})
   model.install(game){told.add(true)}
   assertEquals(true,told.poll(5,TimeUnit.SECONDS));Thread.sleep(1200)
   assertEquals(6,asks.get());assertNull(told.poll())
   // Nothing is asked while a stream plays; after it, the download goes on.
   model.install(game){told.add(it)}
   assertTrue(waitFor(5000){asks.get()==7})
   model.pause();Thread.sleep(1300);assertEquals(7,asks.get());assertNull(told.poll())
   model.resume();assertEquals(true,told.poll(5,TimeUnit.SECONDS));assertEquals(8,asks.get())
  }finally{model.close()}
 }

 /**
  * One Download whose first request is cut off as the app leaves; [answers] are those after the return, null for none. The host lists
  * [job] from request number [since] on, 0 for before Download was pressed. What the page is told, and how many requests it took.
  */
 private fun cutOff(job:String,since:Int,vararg answers:Int?):Pair<Boolean?,Int> {
  val a=host(1);val told=java.util.concurrent.LinkedBlockingQueue<Boolean>();val asks=AtomicInteger()
  val holding=CountDownLatch(1);val cut=CountDownLatch(1)
  val (model,_)=model(a){_,request->when(JSONObject(request).getString("path")){
   "/mygs/v1/jobs/install"->{
    val n=asks.incrementAndGet()
    if(n==1){holding.countDown();cut.await(5,TimeUnit.SECONDS);null} else answers.getOrNull(n-2)?.let{reply(request,it,"""{"error":"install-refused"}""")}
   }
   "/mygs/v1/jobs"->reply(request,200,"""{"jobs":[${if(asks.get()>=since)job else ""}]}""")
   "/mygs/v1/library"->reply(request,200,"""{"games":[]}""")
   else->null
  }}
  try{
   model.resume();assertTrue(waitFor(5000){model.online(a.id)&&(since>0||model.views.any{model.listed(it).isNotEmpty()})})
   model.install(Game(a.id,"c".repeat(64),"Hades","k",false,false,false,"steam",false,"1145360",store="steam")){told.add(it)}
   assertTrue(holding.await(5,TimeUnit.SECONDS));model.pause();cut.countDown()
   Thread.sleep(1300);assertNull("away: nothing is said",told.poll());assertEquals(1,asks.get())
   model.resume()
   return told.poll(5,TimeUnit.SECONDS) to asks.get()
  }finally{model.close()}
 }
 @Test fun leaving_the_app_while_the_host_holds_a_download_is_no_failure(){
  fun job(state:String,kind:String="download",category:String="downloads")="""{"id":"j1","kind":"$kind","store":"steam","game_id":"1145360","phase":{"state":"$state"},"category":"$category"}"""
  assertEquals("asked again",true to 2,cutOff("",1,200))
  assertEquals("the network is not back at once",true to 3,cutOff("",1,null,200))
  // The host took the first request all the same: it is not asked for a second one, however the first ended.
  for(state in listOf("running","completed","cancelled","failed"))assertEquals(state,true to 1,cutOff(job(state),1,200))
  assertEquals("it was still being planned",true to 2,cutOff(job("running"),2,409))
  // A job from before Download was pressed says nothing of it, nor does an uninstall.
  assertEquals(true to 2,cutOff(job("failed"),0,200));assertEquals(false to 2,cutOff(job("failed"),0,409))
  assertEquals(false to 2,cutOff(job("completed","uninstall"),1,409))
  // The upload of its saves is a job of the same game too.
  val upload=job("completed","cloud_upload","background")
  assertEquals(true to 2,cutOff(upload,0,200));assertEquals(false to 2,cutOff(upload,0,409));assertEquals(true to 2,cutOff(upload,1,200))
 }
 @Test fun an_answer_about_the_launcher_is_sent_though_the_first_request_is_still_ending(){
  val a=host(1);val sent=java.util.concurrent.LinkedBlockingQueue<String>();val told=java.util.concurrent.LinkedBlockingQueue<Boolean>();val first=CountDownLatch(1)
  val (model,_)=model(a){_,request->JSONObject(request).let{r->if(!r.getString("path").endsWith("/install"))null else{
   val launcher=r.getJSONObject("body").optString("launcher");sent.add(launcher)
   if(launcher.isEmpty()){first.await(5,TimeUnit.SECONDS);reply(request,400,"{}")} else reply(request,200,"{}")
  }}}
  val game=Game(a.id,"c".repeat(64),"Hades","k",false,false,false,"steam",false,"1145360")
  try{
   model.install(game){told.add(false)};assertEquals("",sent.poll(5,TimeUnit.SECONDS))
   model.install(game,LAUNCHER_ADD){told.add(it)};first.countDown()
   assertEquals(LAUNCHER_ADD,sent.poll(5,TimeUnit.SECONDS));assertEquals(true,told.poll(5,TimeUnit.SECONDS));assertNull(told.poll())
  }finally{model.close()}
 }
 @Test fun a_download_a_host_never_answers_is_a_failure(){
  val a=host(1);val told=java.util.concurrent.LinkedBlockingQueue<Boolean>()
  val (model,_)=model(a){_,_->null}
  try{model.resume();model.install(Game(a.id,"c".repeat(64),"Hades","k",false,false,false,"steam",false,"1145360")){told.add(it)};assertEquals(false,told.poll(8,TimeUnit.SECONDS))}finally{model.close()}
 }

 @Test fun polling_can_start_while_its_first_answer_waits_to_be_shown(){
  val a=host(1)
  val store=listOf(a)
  val pending=java.util.concurrent.LinkedBlockingQueue<()->Unit>()
  val model=LibraryModel({store},{it()},{it()},call={_,request->
   if(JSONObject(request).getString("path")=="/mygs/v1/library")
    reply(request,200,"""{"games":[{"id":"${"a".repeat(64)}","name":"Live"}]}""")
   else null
  },pollUi={pending.add(it)})
  try{
   model.resume()
   val publish=checkNotNull(pending.poll(5,TimeUnit.SECONDS))
   assertFalse(model.views.single().libraryKnown)
   assertTrue(model.titles.isEmpty())
   publish()
   assertTrue(model.views.single().libraryKnown)
   assertEquals("Live",model.titles.single().name)
  }finally{model.close()}
 }

 @Test fun a_paused_library_keeps_no_feature_client_and_so_no_connection(){
  val a=host(1)
  val model=LibraryModel({listOf(a)},{it()},{it()})
  val first=model.client(a.id)
  assertNotNull(first)
  assertNotSame("a client made while paused serves one call",first,model.client(a.id))
  model.close()
 }

 @Test fun a_host_that_does_not_answer_does_not_slow_the_others(){
  val (slow,fast)=host(1) to host(2)
  val release=CountDownLatch(1)
  val asked=ConcurrentHashMap<String,AtomicInteger>()
  val (model,_)=model(slow,fast){h,request->
   val path=JSONObject(request).getString("path")
   // The fast rounds of a download ask for its jobs; the slow host never gets past its library.
   if(path==if(h.id==slow.id)"/mygs/v1/library" else "/mygs/v1/jobs")asked.getOrPut(h.id){AtomicInteger()}.incrementAndGet()
   when {
    h.id==slow.id->{release.await(20,TimeUnit.SECONDS);null}
    path=="/mygs/v1/library"->reply(request,200,"""{"games":[]}""")
    // A download runs: the fast host is asked every ACTIVE_POLL_MS.
    path=="/mygs/v1/jobs"->reply(request,200,"""{"jobs":[{"id":"j1","kind":"install","phase":{"state":"running"}}]}""")
    else->null
   }
  }
  try {
   model.resume()
   assertTrue("the fast host was not asked again while the slow one hung",
    waitFor(LibraryModel.ACTIVE_POLL_MS+3000){(asked[fast.id]?.get()?:0)>=2})
   // The slow host is not asked again while its first poll still runs.
   assertEquals(1,asked[slow.id]?.get())
  }finally{release.countDown();model.close()}
 }

 @Test fun a_library_answer_queued_before_pause_cannot_change_the_view(){
  val a=host(1)
  val posted=java.util.concurrent.LinkedBlockingQueue<()->Unit>()
  val store=listOf(a)
  val model=LibraryModel({store},{it()},{posted.add(it)},call={_,request->
   if(JSONObject(request).getString("path")=="/mygs/v1/library")
    reply(request,200,"""{"games":[]}""","e1")
   else null
  })
  try{
   model.refreshHost(a.id)
   val answer=checkNotNull(posted.poll(5,TimeUnit.SECONDS))
   model.pause()
   answer()
   assertEquals(HostStatus.CHECKING,model.views.single().status)
   assertNull(model.views.single().etag)
  }finally{model.close()}
 }

 @Test fun a_slow_poll_cannot_replace_a_newer_library_answer(){
  val a=host(1)
  val requested=CountDownLatch(1)
  val release=CountDownLatch(1)
  val answered=CountDownLatch(1)
  val calls=AtomicInteger()
  val posted=java.util.concurrent.LinkedBlockingQueue<()->Unit>()
  val store=listOf(a)
  val model=LibraryModel({store},{it()},{posted.add(it)},call={_,request->
   when {
    JSONObject(request).getString("path")!="/mygs/v1/library"->null
    calls.getAndIncrement()==0->{
     requested.countDown()
     check(release.await(5,TimeUnit.SECONDS))
     reply(request,200,"""{"games":[]}""","older").also{answered.countDown()}
    }
    else->reply(request,200,"""{"games":[]}""","newer")
   }
  })
  try{
   model.refreshHost(a.id)
   assertTrue(requested.await(5,TimeUnit.SECONDS))
   model.refreshHost(a.id)
   repeat(2){checkNotNull(posted.poll(5,TimeUnit.SECONDS)).invoke()}
   assertEquals("newer",model.views.single().etag)
   release.countDown()
   assertTrue(answered.await(5,TimeUnit.SECONDS))
   posted.poll(500,TimeUnit.MILLISECONDS)?.invoke()
   assertEquals("newer",model.views.single().etag)
  }finally{release.countDown();model.close()}
 }

 @Test fun a_success_reply_without_a_games_array_keeps_the_last_valid_library(){
  val a=host(1)
  val body="""{"games":[{"id":"${"a".repeat(64)}","name":"A"}]}"""
  val calls=AtomicInteger()
  val posted=java.util.concurrent.LinkedBlockingQueue<()->Unit>()
  val store=listOf(a)
  val model=LibraryModel({store},{it()},{posted.add(it)},call={_,request->
   if(JSONObject(request).getString("path")!="/mygs/v1/library")null
   else if(calls.getAndIncrement()==0)reply(request,200,body,"valid")
   else reply(request,200,"""{"games":null}""","malformed")
  })
  try{
   model.refreshHost(a.id)
   repeat(2){checkNotNull(posted.poll(5,TimeUnit.SECONDS)).invoke()}
   assertEquals("A",model.titles.single().name)
   model.refreshHost(a.id)
   checkNotNull(posted.poll(5,TimeUnit.SECONDS)).invoke()
   assertEquals(listOf("A"),model.titles.map{it.name})
   assertEquals("valid",model.views.single().etag)
  }finally{model.close()}
 }

 @Test fun a_relocation_queued_before_pause_cannot_move_the_host(){
  val a=host(1)
  val posted=java.util.concurrent.LinkedBlockingQueue<()->Unit>()
  val store=listOf(a)
  val model=LibraryModel({store},{it()},{posted.add(it)},call={_,request->
   when(JSONObject(request).getString("path")){
    "/mygs/v1/library"->reply(request,200,"""{"games":[]}""")
    "/mygs/v1/jobs"->reply(request,200,"""{"jobs":[]}""")
    else->null
   }
  },locateCall={_,_,_,_->"""{"ok":true,"address":"10.0.0.9:48189"}"""})
  try{
   model.resume()
   repeat(3){checkNotNull(posted.poll(5,TimeUnit.SECONDS)).invoke()}
   model.networkChanged()
   val relocation=checkNotNull(posted.poll(5,TimeUnit.SECONDS))
   model.pause()
   relocation()
   assertEquals(a.address,store.single().address)
   assertEquals(a.address,model.views.single().host.address)
  }finally{model.close()}
 }

 @Test fun a_poll_that_changes_nothing_redraws_nothing(){
  val a=host(1)
  val body="""{"games":[{"id":"${"a".repeat(64)}","name":"A","installed":true,"launch_ready":true,"source":"steam"}]}"""
  val jobs=java.util.concurrent.atomic.AtomicReference("""{"jobs":[]}""")
  val store=listOf(a)
  val main=java.util.concurrent.Executors.newSingleThreadExecutor();val ran=AtomicInteger()
  val model=LibraryModel({store},{it()},{b->main.execute{b();ran.incrementAndGet()}},call={_,request->
   val r=JSONObject(request)
   when(r.getString("path")){
    "/mygs/v1/library"->if(r.isNull("if_none_match"))reply(request,200,body,"e1") else reply(request,304,"")
    "/mygs/v1/jobs"->reply(request,200,jobs.get())
    else->null
   }
  })
  // One poll posts three blocks: its library answer, the contact, its jobs answer.
  fun poll(){val before=ran.get();model.refreshHost(a.id);assertTrue(waitFor(5000){ran.get()>=before+3})}
  try {
   poll()
   assertEquals("e1",model.views.single().etag)
   val (views,titles)=model.views to model.titles
   val contact=model.lastContact[a.id]
   assertNotNull(contact)
   Thread.sleep(5)
   // A 304 and the same jobs: the views and titles stay the same instances; only the contact time moves.
   poll()
   assertSame(views,model.views);assertSame(titles,model.titles)
   assertTrue(model.lastContact[a.id]!!>contact!!)
   // A job that starts changes the view, not the titles.
   jobs.set("""{"jobs":[{"id":"j1","kind":"install","phase":{"state":"running"}}]}""")
   poll()
   assertNotSame(views,model.views);assertSame(titles,model.titles)
   assertEquals(1,model.jobs(a.id).size)
  }finally{model.close();main.shutdown()}
 }

 @Test fun a_full_answer_with_the_same_body_redraws_nothing_and_writes_no_snapshot(){
  val a=host(1)
  val body="""{"games":[{"id":"${"a".repeat(64)}","name":"A","installed":true,"launch_ready":true,"source":"steam"}]}"""
  val file=java.io.File(java.nio.file.Files.createTempDirectory("library").toFile(),"library.json")
  val store=listOf(a)
  val main=java.util.concurrent.Executors.newSingleThreadExecutor();val ran=AtomicInteger()
  // A host before body ETags: every answer is a 200 with an empty tag.
  val model=LibraryModel({store},{it()},{b->main.execute{b();ran.incrementAndGet()}},LibrarySnapshot(file),call={_,request->
   when(JSONObject(request).getString("path")){
    "/mygs/v1/library"->reply(request,200,body,"")
    "/mygs/v1/jobs"->reply(request,200,"""{"jobs":[]}""")
    else->null
   }
  })
  fun poll(){val before=ran.get();model.refreshHost(a.id);assertTrue(waitFor(5000){ran.get()>=before+3})}
  try {
   poll()
   val kept=java.io.File(file.parentFile,"library/${a.id}")
   assertTrue(kept.delete())
   val (views,titles)=model.views to model.titles
   poll()
   assertSame(views,model.views);assertSame(titles,model.titles)
   assertFalse("an unchanged body rewrote the kept library",kept.exists())
  }finally{model.close();main.shutdown()}
 }

 @Test fun a_job_that_finishes_reloads_its_hosts_library_at_once_and_is_told_once(){
  val a=host(1)
  val libraries=AtomicInteger();val jobReads=AtomicInteger()
  val (model,_)=model(a){_,request->
   when(JSONObject(request).getString("path")){
    "/mygs/v1/library"->{libraries.incrementAndGet();reply(request,200,"""{"games":[{"id":"${"a".repeat(64)}","source":"steam","source_id":"620","store":"steam","installed":true}]}""")}
    "/mygs/v1/jobs"->{
     val state=if(jobReads.incrementAndGet()==1)"running" else "completed"
     reply(request,200,"""{"jobs":[{"id":"u1","kind":"uninstall","store":"steam","game_id":"steam:620","category":"game","title":" Portal ","phase":{"state":"$state"}}]}""")
    }
    else->null
   }
  }
  val told=java.util.concurrent.CopyOnWriteArrayList<String>()
  model.notify={_,_,text->told.add(text)}
  try{
   model.refreshHost(a.id)
   assertTrue(waitFor(5000){jobReads.get()==1})
   model.refreshHost(a.id)
   // The second jobs read sees the uninstall finish: the library is read again without waiting for the next poll.
   assertTrue("the library was not read again",waitFor(5000){libraries.get()>=3})
   assertTrue(waitFor(5000){told.isNotEmpty()})
   Thread.sleep(300)
   assertEquals(listOf("Portal uninstalled"),told.toList())
  }finally{model.close()}
 }

 @Test fun jobs_already_finished_at_the_first_read_stay_quiet_unless_asked_here(){
  val done=GameJob("uninstall","steam","steam:620","completed","","","",null,1.0,1,"u1",category="game",title="Portal")
  val finishes=JobFinishes()
  assertEquals(emptyList<GameJob>(),finishes.fresh("h",listOf(done)){false})
  val other=JobFinishes()
  assertEquals(listOf(done),other.fresh("h",listOf(done)){true})
  // Told once: the next read of the same finished job is not news.
  assertEquals(emptyList<GameJob>(),other.fresh("h",listOf(done)){true})
  val later=done.copy(id="u2")
  assertEquals(listOf(later),finishes.fresh("h",listOf(done,later)){false})
 }

 private val playingBody="""{"playing":[{"hostId":"h1","gameId":"g","device":"GamingPc","deviceId":"pc","yours":false,"state":"playing"}]}"""
 private fun nowPlayingModel(a:PairedHost,answer:(JSONObject,String)->FeatureResponse?):LibraryModel {
  val main=java.util.concurrent.Executors.newSingleThreadExecutor()
  val body="""{"games":[{"id":"${"a".repeat(64)}","name":"A","installed":true,"launch_ready":true,"source":"steam"}]}"""
  return LibraryModel({listOf(a)},{it()},{main.execute(it)},call={_,request->
   val r=JSONObject(request)
   when(r.getString("path")){
    "/mygs/v1/library"->reply(request,200,body,"e1")
    "/mygs/v1/jobs"->reply(request,200,"""{"jobs":[]}""")
    LibraryModel.NOW_PLAYING->answer(r,request)
    else->null
   }
  })
 }

 @Test fun a_host_that_stops_answering_drops_the_now_playing_table(){
  val answering=java.util.concurrent.atomic.AtomicBoolean(true)
  val model=nowPlayingModel(host(1)){r,request->
   if(!answering.get())null
   else if(r.isNull("if_none_match"))reply(request,200,playingBody,"np-1") else {Thread.sleep(50);reply(request,304,"")}
  }
  try {
   model.resume()
   assertTrue(waitFor(5000){model.nowPlaying?.size==1})
   // The host goes away: what it said last is no longer shown as playing.
   answering.set(false)
   assertTrue(waitFor(5000){model.nowPlaying==null})
  }finally{model.close()}
 }

 @Test fun waking_asks_again_at_once_on_a_fresh_request(){
  val asked=java.util.concurrent.LinkedBlockingQueue<Boolean>()
  val model=nowPlayingModel(host(1)){r,request->
   asked.add(r.isNull("if_none_match"))
   // The first answer, then a long poll that hangs (a connection the host restart left dead).
   if(r.isNull("if_none_match")&&asked.size==1)reply(request,200,playingBody,"np-1") else {Thread.sleep(30_000);null}
  }
  try {
   model.resume()
   assertTrue(waitFor(5000){model.nowPlaying?.size==1})
   assertEquals(true,asked.poll(5,TimeUnit.SECONDS));assertEquals(false,asked.poll(5,TimeUnit.SECONDS))
   model.wake()
   assertEquals("a fresh request, not the hung long poll",true,asked.poll(2,TimeUnit.SECONDS))
  }finally{model.close()}
 }
 @Test fun waking_reads_the_library_again_while_an_old_read_still_hangs(){
  val reads=java.util.concurrent.atomic.AtomicInteger();val hang=java.util.concurrent.CountDownLatch(1)
  val (model,_)=model(host(1)){_,request->
   if(JSONObject(request).getString("path")!="/mygs/v1/library")null
   else if(reads.incrementAndGet()==1){hang.await(20,TimeUnit.SECONDS);null} else reply(request,200,"""{"games":[]}""")
  }
  try{
   model.resume();assertTrue(waitFor(5000){reads.get()==1})
   model.wake()
   assertTrue("at once, not at the next round",waitFor(3000){reads.get()>=2&&model.views.single().status==HostStatus.ONLINE})
  }finally{hang.countDown();model.close()}
 }
 private fun games(vararg names:String)="""{"games":[${names.mapIndexed{i,n->"""{"id":"${"$i".repeat(64)}","name":"$n"}"""}.joinToString(",")}]}"""
 private val DOWNLOAD="""{"jobs":[{"id":"j1","kind":"download","category":"downloads","phase":{"state":"running"}}]}"""

 @Test fun a_download_is_followed_by_its_jobs_and_the_library_read_only_when_one_changes_state(){
  val reads=ConcurrentHashMap<String,AtomicInteger>();val state=java.util.concurrent.atomic.AtomicReference("running")
  val (busy,idle)=host(1) to host(2)
  fun asked(h:PairedHost,path:String)=reads["${h.id}$path"]?.get()?:0
  val (model,_)=model(busy,idle){h,request->
   val path=JSONObject(request).getString("path");reads.getOrPut("${h.id}$path"){AtomicInteger()}.incrementAndGet()
   when{
    path=="/mygs/v1/library"->reply(request,200,games(),"e1")
    path=="/mygs/v1/jobs"&&h.id==idle.id->reply(request,200,"""{"jobs":[]}""")
    path=="/mygs/v1/jobs"->reply(request,200,"""{"jobs":[{"id":"j1","kind":"download","category":"downloads","phase":{"state":"${state.get()}"},"progress":{"fraction":0.${asked(h,path)}}}]}""")
    else->null
   }
  }
  fun job()=model.views.first{it.host.id==busy.id}.jobs.singleOrNull()
  try{
   model.resume()
   // Two fast rounds: the percent moves on, the library is not asked for again, nor anything of the other host.
   assertTrue(waitFor(LibraryModel.ACTIVE_POLL_MS*2+3000){asked(busy,"/mygs/v1/jobs")>=3&&job()?.fraction==0.3f})
   assertEquals(1,asked(busy,"/mygs/v1/library"));assertEquals(1,asked(idle,"/mygs/v1/library"));assertEquals(1,asked(idle,"/mygs/v1/jobs"))
   state.set("paused_by_user")
   assertTrue(waitFor(LibraryModel.ACTIVE_POLL_MS+3000){asked(busy,"/mygs/v1/library")==2&&job()?.state=="paused_by_user"})
  }finally{model.close()}
 }

 @Test fun a_round_of_a_download_does_not_lose_a_library_still_on_its_way(){
  val reads=AtomicInteger();val hang=CountDownLatch(1)
  val (model,_)=model(host(1)){_,request->
   when(JSONObject(request).getString("path")){
    "/mygs/v1/library"->when(reads.incrementAndGet()){
     1->reply(request,200,games("Old"),"e1")
     2->{hang.await(20,TimeUnit.SECONDS);reply(request,200,games("New"),"e2")}
     else->reply(request,200,games("New"),"e2")
    }
    "/mygs/v1/jobs"->reply(request,200,DOWNLOAD)
    else->null
   }
  }
  try{
   model.resume();assertTrue(waitFor(5000){model.titles.singleOrNull()?.name=="Old"&&model.views.single().jobs.isNotEmpty()})
   // Asked for after Close game or a finished job; the slow answer is overtaken by the next round.
   model.refreshHost(host(1).id)
   assertTrue(waitFor(LibraryModel.ACTIVE_POLL_MS+3000){model.titles.single().name=="New"})
  }finally{hang.countDown();model.close()}
 }

 @Test fun coming_back_at_once_reads_the_library_at_once(){
  val reads=AtomicInteger()
  val (model,_)=model(host(1)){_,request->
   if(JSONObject(request).getString("path")=="/mygs/v1/library")reply(request,200,games(if(reads.incrementAndGet()==1)"Old" else "New"),"e${reads.get()}") else null
  }
  try{
   model.resume();assertTrue(waitFor(5000){model.titles.singleOrNull()?.name=="Old"})
   model.pause();model.resume()
   assertTrue(waitFor(2500){model.titles.single().name=="New"})
  }finally{model.close()}
 }

 /** Downloads' own reads: one list with the background jobs, which change nothing for the library. */
 @Test fun downloads_in_front_reads_the_jobs_faster_and_the_library_at_its_own_pace(){
  val reads=ConcurrentHashMap<String,AtomicInteger>();val a=host(1);val answers=java.util.concurrent.atomic.AtomicBoolean(true);val state=java.util.concurrent.atomic.AtomicReference("running")
  fun asked(path:String)=reads[path]?.get()?:0
  val (model,_)=model(a){_,request->
   val r=JSONObject(request);val path=r.getString("path");reads.getOrPut(path){AtomicInteger()}.incrementAndGet()
   when{
    path=="/mygs/v1/library"->reply(request,200,games(),"e1")
    path!="/mygs/v1/jobs"->null
    !answers.get()->reply(request,503,"{}")
    else->{
     assertEquals("""["downloads","game","background"]""",r.getJSONObject("body").getJSONArray("categories").toString())
     reply(request,200,"""{"jobs":[{"id":"m","kind":"move","category":"background","phase":{"state":"${state.get()}"}},{"id":"d","kind":"download","category":"downloads","phase":{"state":"paused_by_user"}}]}""")
    }
   }
  }
  fun view()=model.views.single()
  fun own()=model.background[view().host.id].orEmpty()
  val ticks=AtomicInteger()
  try{
   model.resume()
   assertTrue(waitFor(5000){own().size==1})
   assertEquals(listOf("d"),view().jobs.map{it.id});assertEquals(listOf("d","m"),model.listed(view()).map{it.id})
   // A background job sets no pace of its own.
   assertEquals(LibraryModel.POLL_MS,pollInterval(model.views));Thread.sleep(300);assertEquals(1,asked("/mygs/v1/jobs"))
   val follow=CoroutineScope(Dispatchers.Default).launch{model.followJobs{ticks.incrementAndGet()}}
   assertTrue("at once",waitFor(1000){asked("/mygs/v1/jobs")==2})
   state.set("completed")
   assertTrue(waitFor(JOBS_READ_MS+1500){own().single().isFinished()})
   assertEquals("the end of a background job changes no game",1,asked("/mygs/v1/library"))
   // A read that failed shows the host as away until the next one.
   answers.set(false);assertTrue(waitFor(JOBS_READ_MS+1500){!view().answers});assertEquals(2,model.listed(view()).size)
   answers.set(true);assertTrue(waitFor(JOBS_READ_MS+1500){view().answers})
   assertTrue(ticks.get()>=3)
   follow.cancel();assertTrue(waitFor(2000){follow.isCompleted});Thread.sleep(500)
   val left=asked("/mygs/v1/jobs");Thread.sleep(JOBS_READ_MS+500);assertTrue("no longer in front",asked("/mygs/v1/jobs")<=left+1)
  }finally{model.close()}
 }

 @Test fun a_taken_action_shows_the_list_after_it_before_its_buttons_are_free(){
  val a=host(1);val asked=java.util.concurrent.CopyOnWriteArrayList<String>();var status=200
  val taken=java.util.concurrent.atomic.AtomicBoolean();val refused=AtomicInteger();val hold=CountDownLatch(1)
  val (model,_)=model(a){_,request->
   val path=JSONObject(request).getString("path").also(asked::add)
   when(path){
    "/mygs/v1/library"->reply(request,200,games(),"e1")
    "/mygs/v1/jobs"->reply(request,200,if(taken.get())DOWNLOAD.replace("running","paused_by_user") else DOWNLOAD)
    else->{hold.await(5,TimeUnit.SECONDS);if(status==200)taken.set(true);reply(request,status,"{}")}
   }
  }
  try{
   model.refreshHost(a.id);assertTrue(waitFor(5000){model.jobs(a.id).size==1})
   val job=model.jobs(a.id).single();val key=a.id to "j1"
   asked.clear()
   model.controlJob(a.id,job,"pause"){refused.incrementAndGet()}
   assertEquals("pause",model.jobAsked[key])
   // Pressed again while the host has not answered: asked once.
   model.controlJob(a.id,job,"pause"){refused.incrementAndGet()}
   hold.countDown()
   assertTrue(waitFor(5000){key !in model.jobAsked})
   assertEquals("no Pause to press again",listOf("resume","cancel"),jobActions(model.jobs(a.id).single()))
   assertEquals(listOf("/mygs/v1/jobs/pause","/mygs/v1/jobs"),asked.take(2));assertEquals(1,asked.count{it.endsWith("/pause")})
   assertTrue("the games may have changed with it",waitFor(5000){"/mygs/v1/library" in asked})
   assertEquals(0,refused.get())
   // Refused by the host: said once, and the buttons are free again. One the job does not offer is not sent.
   status=409;model.controlJob(a.id,model.jobs(a.id).single(),"resume"){refused.incrementAndGet()}
   assertTrue(waitFor(5000){refused.get()==1});assertTrue(model.jobAsked.isEmpty())
   model.controlJob(a.id,job.copy(state="completed"),"pause"){refused.incrementAndGet()}
   assertEquals(2,refused.get());assertEquals(1,asked.count{it.endsWith("/pause")})
  }finally{hold.countDown();model.close()}
 }
}
