package app.mygs.core.settings

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.mygs.core.library.Game
import app.mygs.core.library.Title
import app.mygs.core.stream.FOLLOW_GAME
import app.mygs.core.stream.parseResolution
import app.mygs.receiver.FeatureResponse
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit

/**
 * A game's own values on this device, kept by the host the game copy is on:
 * `/mygs/v1/games/<id>/device-values`. [games] stays the cache the views read at once: a refresh reads the host's
 * values into it, and each change made through a view with a copy ([GameStreamSettings.forGame]) is sent to that
 * copy's host. A host that does not answer leaves the cache as it is; the failure is logged, never shown.
 * Values a build from before this change kept only on this device are sent once per copy before the host's are read ([refreshNow]).
 */
class HostGameValues(
 private val games:GameStreamSettings,
 /** One feature route on a host, blocking: [LibraryModel.feature]. */
 private val call:(hostId:String,method:String,path:String,body:JSONObject?)->FeatureResponse?,
 /** Runs a block off the UI thread. */
 private val run:(()->Unit)->Unit,
 /** The frame rate Display refresh asks for on this device: what a game's Display refresh is kept as on the host. */
 private val displayRate:()->Int,
 /** Runs a block on the UI thread. */
 private val post:(()->Unit)->Unit={it()},
){
 /** Raised after a refresh filled the cache: a view built before it is built again. */
 var version by mutableStateOf(0);private set

 init{games.changed={title,copy,keys->games.values(title).let{now->owe(copy,keys.associateWith{now[it]})};sendSoon(copy)}}

 /**
  * What was changed (pref key to value) or reset (null) here and [copy]'s host has not taken yet, kept over a restart. By
  * copy and with its value: the cache is the title's, and another copy's host may fill it meanwhile. A refresh sends it
  * first and never writes over it.
  */
 private fun owed(copy:Game):Map<String,Any?> =games.noted(owedName(copy)).takeIf{it.isNotEmpty()}?.let{runCatching{JSONObject(it)}.getOrNull()}
  ?.let{o->o.keys().asSequence().associateWith{k->o.get(k).takeUnless{it==JSONObject.NULL}}}.orEmpty()
 private fun note(copy:Game,owed:Map<String,Any?>)=games.note(owedName(copy),if(owed.isEmpty())"" else JSONObject().apply{owed.forEach{(k,v)->put(k,v?:JSONObject.NULL)}}.toString())
 private fun owedName(copy:Game)="host_values_owed#${copy.hostId}#${copy.id}"
 private fun owe(copy:Game,changed:Map<String,Any?>)=games.together{note(copy,owed(copy)+changed)}
 private val turns=ConcurrentHashMap<String,Any>()
 /** One exchange of a copy's values at a time, so what is sent last is the newest and an answer is never older than what was sent. */
 private fun <T> turn(copy:Game,body:()->T):T=synchronized(turns.getOrPut(padKey(copy)){Any()},body)
 /** Each copy's changes made here, how many of them the last send knew, and the copies with a send on its way. */
 private val changes=ConcurrentHashMap<String,Int>()
 private val tried=ConcurrentHashMap<String,Int>()
 private val sending=ConcurrentHashMap.newKeySet<String>()
 /**
  * Sends what [copy] is owed soon. One send per copy at a time takes the later changes along, so a host that does not
  * answer holds one worker, not all of them; after a failure they wait for the next change or refresh.
  */
 private fun sendSoon(copy:Game){
  val k=padKey(copy);changes.merge(k,1,Int::plus)
  run{
   // Read again once this send is over: a change meanwhile found it under way and left itself to it.
   while(tried[k]!=changes[k]&&sending.add(k)){
    val taken=try{tried[k]=changes.getValue(k);send(copy)}finally{sending.remove(k)}
    if(!taken)break
   }
  }
 }
 /**
  * Sends [copy]'s host everything it is owed; false when it did not answer or could not take it now. A host refuses a
  * whole write for one value it does not know, so a refused one goes again value by value: only that value stays owed,
  * and a reset it refuses has nothing to reset there.
  */
 private fun send(copy:Game):Boolean=turn(copy){
  val sent=owed(copy)
  if(sent.isEmpty())return@turn true
  val all=put(copy,sent)
  if(values(all)!=null){settle(copy,sent);return@turn true}
  if(all?.status!=REFUSED)return@turn false
  for((k,v) in sent){
   val r=if(sent.size==1)all else put(copy,mapOf(k to v))
   if(values(r)!=null||r?.status==REFUSED&&v==null)settle(copy,mapOf(k to v)) else if(r?.status!=REFUSED)return@turn false
  }
  true
 }
 /** [sent] is no longer owed, but for what was changed again since. */
 private fun settle(copy:Game,sent:Map<String,Any?>)=games.together{note(copy,owed(copy).filterNot{(k,v)->k in sent&&sent[k]==v})}

 private fun path(copy:Game)="/mygs/v1/games/${copy.id}/device-values"
 private fun mark(copy:Game)="host_values_migrated#${copy.hostId}#${copy.id}"
 private fun log(what:String,copy:Game)=runCatching{android.util.Log.w("MygsGameValues","$what host=${copy.hostId.take(8)} game=${copy.id.take(8)}")}
 private fun values(r:FeatureResponse?)=r?.takeIf{it.status==200}?.json()?.optJSONObject("values")
 /** One request to [copy]'s host, blocking; null when it did not answer. */
 private fun ask(copy:Game,method:String,path:String,body:JSONObject?=null)=runCatching{call(copy.hostId,method,path,body)}.getOrNull()

 /** Sends [prefs] (pref key to value; null is back to the general setting) to [copy]'s host in one write. */
 private fun put(copy:Game,prefs:Map<String,Any?>):FeatureResponse? {
  val body=JSONObject()
  prefs.forEach{(k,v)->REGISTRY[k]?.let{body.put(it,toRegistry(k,v,displayRate())?:JSONObject.NULL)}}
  val r=ask(copy,"PUT",path(copy),JSONObject().put("values",body))
  if(values(r)==null)log("write failed status=${r?.status}",copy)
  return r
 }

 /**
  * Reads [copy]'s values into [title]'s cache, blocking. While the copy is not migrated, [title]'s values kept on
  * this device are sent first, read back and compared, then the copy is marked migrated; until then a refresh
  * leaves the cache alone. The cache entries are never deleted by the migration: they are the cache. False on any failure.
  */
 fun refreshNow(title:Title,copy:Game):Boolean=turn(copy){
  // Not migrated: everything of the title's is owed to this copy's host, under what was changed for this copy itself. In one
  // step, so a change made meanwhile is never noted over with an older value.
  val (own,local)=if(games.marked(mark(copy)))emptyMap<String,Any?>() to emptyMap() else games.together{owed(copy).let{own->own to (games.values(title)+own).also{note(copy,it)}}}
  exchange(title,copy,local).also{ok->
   // The title's own values may change through another copy before the next try, which reads them again.
   if(!ok&&local.isNotEmpty())games.together{note(copy,owed(copy).filterNot{(k,v)->k !in own&&k in local&&local[k]==v})}
  }
 }
 /** Sends what is owed and reads the host's values into the cache; [local]: what a copy not migrated yet was owed by it. */
 private fun exchange(title:Title,copy:Game,local:Map<String,Any?>):Boolean {
  if(!send(copy))return false
  val host=values(ask(copy,"GET",path(copy)))?:return false.also{log("read failed",copy)}
  if(local.isNotEmpty()){
   // What the host refused, or was changed since, is still owed and not there yet.
   val left=owed(copy).keys
   val sent=local.filterKeys{it !in left}.mapNotNull{(k,v)->REGISTRY[k]?.let{r->toRegistry(k,v,displayRate())?.let{r to it}}}
   if(sent.any{(k,v)->!same(v,host.opt(k))}){log("migration check failed",copy);return false}
  }
  games.mark(mark(copy))
  // What was changed here since is newer than this answer.
  games.replace(title,fromHost(host)){owed(copy)}
  post{version++}
  return true
 }

 /** [refreshNow], waited for at most [timeoutMs] (before a launch); past it the cache is used as it is. */
 fun refresh(title:Title,copy:Game,timeoutMs:Long=1500):Boolean {
  val task=FutureTask{refreshNow(title,copy)}
  Thread(task,"mygs-game-values").apply{isDaemon=true}.start()
  return runCatching{task.get(timeoutMs,TimeUnit.MILLISECONDS)}.getOrDefault(false)
 }
 /** [refreshNow] off the UI thread (a game page opened); [version] rises once it filled the cache. */
 fun refreshLater(title:Title,copy:Game)=run{readControllerType(copy);readLayouts(copy);refreshNow(title,copy)}

 private fun padKey(copy:Game)="${copy.hostId}#${copy.id}"
 /** Each copy's Virtual controller as its host keeps it for every device (`/mygs/v1/games/<id>/game-values`). */
 private val pads=HostPick<String>(run,post)
 private fun padPath(copy:Game)="/mygs/v1/games/${copy.id}/game-values"
 private fun padOf(r:FeatureResponse?)=values(r)?.optString(VIRTUAL_PAD)?.takeIf{it in PAD_VALUES}
 /** What Automatic picks for each copy when the game's list decides, as its host says. */
 private val automatic=mutableStateMapOf<String,String>()
 private fun automaticOf(r:FeatureResponse?)=r?.json()?.optString("automatic_pad")?.takeIf{it in PAD_VALUES&&it!="auto"||it=="switch_pro"}
 /** The kind Automatic picks for [copy] when its list decides, else null (Automatic follows the pad held). */
 fun automaticType(copy:Game):String? =automatic[padKey(copy)]
 /** [copy]'s Virtual controller, or null until its host answered ([readControllerType]). */
 fun controllerType(copy:Game):String? =pads[padKey(copy)]
 /** [copy]'s Virtual controller is set for it on its host (anything but Automatic). */
 fun controllerTypeChanged(copy:Game)=controllerType(copy).let{it!=null&&it!="auto"}
 /** Reads [copy]'s Virtual controller from its host, blocking. */
 fun readControllerType(copy:Game){
  val k=padKey(copy)
  pads.read(k){
   val r=ask(copy,"GET",padPath(copy))
   padOf(r)?.also{val a=automaticOf(r);post{if(a!=null)automatic[k]=a else automatic.remove(k)}}
  }
 }
 /** Shows [value] at once and sends it to [copy]'s host, which switches a running game's controllers live; a refusal puts the host's value back. Null resets it to Automatic. */
 fun changeControllerType(copy:Game,value:String?)=pads.pick(padKey(copy),value?:"auto"){
  val r=ask(copy,"PUT",padPath(copy),JSONObject().put("values",JSONObject().put(VIRTUAL_PAD,value?:JSONObject.NULL)))
  val now=padOf(r)
  if(now==null)log("controller type failed status=${r?.status}",copy)
  HostPick.Answer(now)
 }

 /** Each copy's controller layouts on its host: their names in order and the one every pad uses. */
 private val layouts=HostPick<GameLayouts>(run,post)
 /** The run ([Game.lastPlayed]) each copy's last pick could not reach: its deferred note ends with that run. UI thread. */
 private val deferredRun=HashMap<String,Long>()
 private fun layoutsPath(copy:Game)="/mygs/v1/games/${copy.id}/controller-layouts"
 private fun layoutsOf(r:FeatureResponse?)=r?.takeIf{it.status==200}?.json()?.let{runCatching{GameLayouts.parse(it)}.getOrNull()}
 /** [copy]'s layouts, or null until its host answered ([readLayouts]); a host without layouts never answers. */
 fun layouts(copy:Game):GameLayouts? =layouts[padKey(copy)]
 /** [copy] plays with a layout of its own on any pad. */
 fun layoutChanged(copy:Game)=layouts(copy)?.let{it.active!=null||it.others.isNotEmpty()}==true
 /** Reads [copy]'s layouts from its host, blocking. The last pick's note stays while the host still reports that selection, and a deferred one only until the game is started again. */
 fun readLayouts(copy:Game){
  val k=padKey(copy)
  layouts.read(k,{l->layouts[k]?.takeIf{it.active==l.active&&it.others==l.others&&(it.note!=NEXT_LAUNCH||deferredRun[k]==copy.lastPlayed)}?.let{l.copy(note=it.note)}?:l}){
   layoutsOf(ask(copy,"GET",layoutsPath(copy)))
  }
 }
 /**
  * Shows [id] (null: Default) as the layout of every pad at once and sends it to [copy]'s host, which sets the game's
  * default and clears each pad family's own choice in one write, then applies it live. A refusal or no answer reads
  * the host again and says why on the row.
  */
 fun changeLayout(copy:Game,id:String?){
  val k=padKey(copy);val shown=layouts[k]?:return
  layouts.pick(k,shown.copy(active=id,others=emptySet(),note=null)){
   val r=ask(copy,"PUT","${layoutsPath(copy)}/active",JSONObject().put("choice","default").put("layout_id",id?:JSONObject.NULL).put("only",true))
   val now=layoutsOf(r)
   if(now!=null){
    val note=if(r?.json()?.optString("live")=="failed")NEXT_LAUNCH else null
    HostPick.Answer(now){deferredRun[k]=copy.lastPlayed;it.copy(note=note)}
   }else{
    log("layout failed status=${r?.status}",copy)
    val note=refusal(r)
    // What the host keeps now: a pick it never answered may have landed, and a layout gone elsewhere is no longer listed.
    HostPick.Answer(layoutsOf(ask(copy,"GET",layoutsPath(copy)))){it.copy(note=note)}
   }
  }
 }
 /** Why the host did not take a pick, from its typed code. */
 private fun refusal(r:FeatureResponse?):String {
  val code=r?.json()?.optJSONObject("error")?.optString("code")
  return when{r==null->"Host not reached";code=="device-not-allowed"->"Not allowed on this device";else->"Not changed"}
 }

 /** Use defaults for [title]'s [row] (null: every row), sent to [copy]'s host. */
 fun reset(title:Title,copy:Game?,row:String?=null){
  val keys=if(row==null)GameStreamSettings.KEYS else setOfNotNull(GameStreamSettings.ROW_KEYS[row])
  games.together{games.reset(title,row);copy?.let{owe(it,keys.associateWith{null})}}
  copy?.let(::sendSoon)
 }

 companion object {
  /** The host's per-game controller type: Automatic, Xbox, Xbox 360 or DualSense, the same on every device. */
  const val VIRTUAL_PAD="input.virtual_pad"
  private const val NEXT_LAUNCH="Applies next launch"
  /** The status of a write with a value the host does not take. */
  private const val REFUSED=400
  val PAD_VALUES=listOf("auto","xbox","xbox_360","dualsense","dualshock4")
  /** Each pref key of [GameStreamSettings.KEYS] and its registry key (core/src/settings_registry.rs `DEVICE_GAME_KEYS`). */
  val REGISTRY=mapOf(
   "resolution" to "display.resolution","fps" to "display.fps","hdr" to "display.hdr","picture_fit" to "display.aspect",
   "frame_pacing" to "streaming.frame_pacing","match_refresh_mode" to "streaming.match_refresh",
   "bitrate_mbps" to "streaming.bitrate","max_bitrate_mbps" to "streaming.max_bitrate","codec" to "streaming.video_codec",
   "latency" to "streaming.latency","chroma" to "streaming.chroma","fec" to "streaming.fec",
   "stream_audio" to "streaming.audio","audio_channels" to "streaming.audio_channels","microphone" to "streaming.microphone",
   "audio_codec" to "streaming.audio_codec","system_audio_effects" to "streaming.system_audio_effects","audio_frame" to "streaming.audio_frame",
   "deadzone" to "input.deadzone","swap_face_buttons" to "input.swap_face_buttons",
   "capture_mouse" to "input.capture_mouse","touch_mode" to "input.touch_mode","touch_sensitivity" to "input.touch_sensitivity",
   "stats" to "streaming.stats_bar","stats_position" to "streaming.stats_position","stats_overlay" to "streaming.stats_overlay",
  )
  private val BOOLEANS=setOf("hdr","stream_audio","microphone","system_audio_effects","swap_face_buttons","capture_mouse","stats","stats_overlay")
  private val INTS=setOf("fps","bitrate_mbps","max_bitrate_mbps","deadzone","touch_sensitivity")

  /** The even width of a 16:9 picture [height] high: 480 is 854 × 480. */
  fun width(height:Int)=(height*8+4)/9*2

  /**
   * A pref value as the registry keeps it; null is the general setting. A height is its 16:9 size, 0 "current".
   * Frame rate 0 is unset.
   */
  // shortcut: Display refresh has no registry form, so it is kept as the rate it resolves to on this device ([displayRate]); a registry choice for it would keep it.
  fun toRegistry(pref:String,value:Any?,displayRate:Int):Any? =when(pref){
   "resolution"->when(value){0->"current";is Int->"${width(value)}x$value";is String->value;else->null}
   "fps"->when(value){null,0->null;ClientSettings.DISPLAY_REFRESH->displayRate;else->value}
   "fec"->when(value){true->"on";false->"off";else->value}
   else->value
  }
  /** A registry value as [pref] keeps it, or null where it is not one: a 16:9 size is its height, "current" 0. */
  fun fromRegistry(pref:String,value:Any?):Any? =when{
   value==null||value==JSONObject.NULL->null
   pref=="resolution"->(value as? String)?.let{s->if(s=="current")0 else if(s==FOLLOW_GAME)s else parseResolution(s)?.let{(w,h)->if(w==width(h))h else s}}
   pref in BOOLEANS->value as? Boolean
   pref in INTS->(value as? Number)?.toInt()
   else->value as? String
  }
  /** The host's `values` as pref values. */
  fun fromHost(values:JSONObject):Map<String,Any> =REGISTRY.mapNotNull{(p,r)->fromRegistry(p,values.opt(r))?.let{p to it}}.toMap()
  private fun same(a:Any?,b:Any?)=if(a is Number&&b is Number)a.toLong()==b.toLong() else a==b
 }
}

/**
 * A value each game copy's host keeps for every device, by copy: read from the host and picked here. A pick shows at
 * once; picks go to the host one at a time and only the last is sent. [work] runs a block off the UI thread, [post] on it.
 */
private class HostPick<T:Any>(private val work:(()->Unit)->Unit,private val post:(()->Unit)->Unit){
 /** What the host keeps after a pick (null: it did not say), and what the row adds to the value shown then. */
 class Answer<T>(val value:T?,val shown:(T)->T={it})
 private val shown=mutableStateMapOf<String,T>()
 /** What each host last said, without a pick on its way: what a refused pick goes back to. UI thread. */
 private val confirmed=HashMap<String,T>()
 /** Each copy's last pick made and last one sent: a read is not asked for behind one that waits, and not shown once one overtook it. */
 private val picks=ConcurrentHashMap<String,Int>()
 private val sent=ConcurrentHashMap<String,Int>()
 private val locks=ConcurrentHashMap<String,Any>()
 /** Null until the host answered. */
 operator fun get(k:String):T? =shown[k]
 /** Blocking. [ask] reads the host's value, null when it did not answer: what is shown stays. [keep] makes the value shown of the one read. */
 fun read(k:String,keep:(T)->T={it},ask:()->T?){
  // One request per copy at a time, its result posted before the lock is let go, so results land in request order.
  synchronized(locks.getOrPut(k){Any()}){
   val seen=picks[k]
   if(seen!=sent[k])return
   val v=ask()?:return
   post{confirmed[k]=v;if(picks[k]==seen)shown[k]=keep(v)}
  }
 }
 fun pick(k:String,value:T,send:()->Answer<T>){
  val mine=picks.merge(k,1,Int::plus)!!
  shown[k]=value
  work{synchronized(locks.getOrPut(k){Any()}){
   if(picks[k]==mine){
    val answer=send()
    sent[k]=mine
    post{
     answer.value?.let{confirmed[k]=it}
     if(picks[k]==mine)confirmed[k].let{if(it==null)shown.remove(k) else shown[k]=answer.shown(it)}
    }
   }
  }}
 }
}

/**
 * A game's saved layouts in its host's order, the game's default ([active], null: Default), the other choices that
 * have their own layout ([others]: pad families), and the line under the row ([note]: why a pick did not apply).
 */
data class GameLayouts(val names:List<Pair<String,String>>,val active:String?,val others:Set<String> =emptySet(),val note:String?=null){
 companion object {
  fun parse(o:JSONObject):GameLayouts {
   val list=o.getJSONArray("layouts");val active=o.optJSONObject("active")
   val others=active?.keys()?.asSequence()?.filter{it!="default"&&active.optString(it).isNotEmpty()}?.toSet().orEmpty()
   return GameLayouts((0 until list.length()).map{list.getJSONObject(it).let{l->l.getString("id") to l.getString("name")}},active?.optString("default")?.takeIf{it.isNotEmpty()},others)
  }
 }
}
