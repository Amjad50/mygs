package app.mygs.ui

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.SystemClock
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.lifecycle.lifecycleScope
import app.mygs.core.hosts.PairedHost
import app.mygs.core.library.Game
import app.mygs.core.library.LibraryModel
import app.mygs.core.library.Title
import app.mygs.core.stream.MatrixRequest
import app.mygs.core.stream.Phase
import app.mygs.core.stream.StreamPlayer
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/**
 * The stream test hook for an outside test driver: "start" (a [MatrixRequest]) plays a game through the app's own paired
 * player with the run's picture, "stop" (its token) ends it, "list" logs the playable games. Requests come as [action]
 * broadcasts; only ADB's shell holds DUMP, so no other app can send them. Built only with test hooks.
 */
abstract class StreamMatrix(private val activity:ComponentActivity,private val model:LibraryModel,private val player:StreamPlayer,private val action:String):BroadcastReceiver(){
 private var task:Job?=null
 private var active:MatrixRequest?=null
 protected var launched=false;private set

 /** Why this app cannot run [request], or null. */
 protected open fun refuses(request:MatrixRequest):String?=null
 /** The picture this device offers for [request], or null when it cannot decode it. */
 protected abstract fun probe(screen:android.view.Display,codec:String,request:MatrixRequest):JSONObject?
 protected abstract fun play(request:MatrixRequest,host:PairedHost,title:Title,game:Game,offered:JSONObject)
 /** The last report of a run that played to its end. */
 protected open fun done()="done"
 protected open fun stopped(){}

 fun register(){
  if(android.os.Build.VERSION.SDK_INT>=33)activity.registerReceiver(this,IntentFilter(action),Manifest.permission.DUMP,null,Context.RECEIVER_EXPORTED)
  else activity.registerReceiver(this,IntentFilter(action),Manifest.permission.DUMP,null)
 }

 override fun onReceive(context:Context,intent:Intent){
  if(intent.action!=action)return
  // "list" logs what this device can play, so a test run can pick a real game by id.
  if(intent.hasExtra("list")){
   for(title in model.titles)for(game in title.copies)
    Log.i(TAG,"title id=${game.id} ready=${game.ready} running=${game.running} online=${model.online(game.hostId)} source=${game.source} name=${game.name}")
   Log.i(TAG,"titles done")
   return
  }
  val stop=intent.getStringExtra("stop")
  if(stop!=null){
   if(stop==active?.token)stop()
   return
  }
  val request=runCatching{MatrixRequest.parse(intent.getStringExtra("start")?:return)}.getOrNull()?:return
  if(active!=null){report(request,"failed busy");return}
  active=request
  task=activity.lifecycleScope.launch{
   try{run(request)}
   catch(error:kotlinx.coroutines.CancellationException){throw error}
   catch(error:RuntimeException){Log.w(TAG,"Matrix receiver error",error);report(request,"failed receiver_error")}
   finally{if(active==request)stop()}
  }
 }

 private suspend fun run(request:MatrixRequest){
  refuses(request)?.let{return report(request,it)}
  val deadline=SystemClock.elapsedRealtime()+120_000
  fun findGame()=model.titles.firstNotNullOfOrNull{title->
   title.copies.firstOrNull{game->game.id==request.game&&(request.anyGame||game.name==SCENE)&&game.ready&&model.online(game.hostId)}
    ?.let{title to it}
  }
  var match=findGame()
  while(match==null&&SystemClock.elapsedRealtime()<deadline){delay(250);match=findGame()}
  val (title,game)=match?:return report(request,"failed game_unavailable")
  val host=model.host(game.hostId)?:return report(request,"failed host_unavailable")
  // The previous run's stream and game may still be closing; give them time before calling it busy.
  val idleBy=SystemClock.elapsedRealtime()+45_000
  while((player.active||findGame()?.second?.running==true)&&SystemClock.elapsedRealtime()<idleBy)delay(500)
  if(player.active||findGame()?.second?.running==true)return report(request,"failed busy")
  val offered=runCatching{
   @Suppress("DEPRECATION")
   val screen=if(android.os.Build.VERSION.SDK_INT>=30)activity.display else activity.windowManager.defaultDisplay
   val codec=checkNotNull(request.preferences.codec.wire)
   screen?.let{probe(it,codec,request)}?.put("codecs",JSONArray(listOf(codec)))
  }.getOrNull()?:return report(request,"unsupported decoder")
  launched=true
  report(request,"starting")
  val before=player.phase
  play(request,host,title,game,offered)
  while(SystemClock.elapsedRealtime()<deadline){
   val phase=player.phase
   // The last run leaves Ended behind until this start replaces it.
   if((phase is Phase.Asking||phase is Phase.Ended)&&phase!==before)return report(request,"failed launch")
   val facts=player.facts
   if(phase is Phase.Playing&&facts!=null){
    if(!request.matches(facts))return report(request,"unsupported negotiated_mode")
    if(player.renderedFrameCount()>0)break
   }
   delay(100)
  }
  if(player.renderedFrameCount()==0L)return report(request,"failed startup_timeout")
  report(request,"playing")
  val end=SystemClock.elapsedRealtime()+request.duration*1000L
  while(SystemClock.elapsedRealtime()<end){
   if(player.phase !is Phase.Playing)return report(request,"failed stream_ended")
   delay(minOf(250,(end-SystemClock.elapsedRealtime()).coerceAtLeast(0)))
  }
  report(request,done())
 }

 private fun stop(){
  val game=active?.game
  val phase=player.phase
  if(launched&&phase is Phase.Playing&&phase.game.id==game)player.closeGame()
  if(launched&&phase is Phase.Starting&&phase.game.id==game)player.leave()
  if(launched&&phase is Phase.Asking&&phase.game.id==game)player.answer(false)
  val job=task
  stopped()
  task=null;active=null;launched=false
  job?.cancel()
 }

 fun unregister(){stop();activity.unregisterReceiver(this)}

 private fun report(request:MatrixRequest,result:String){Log.i(TAG,"${request.token} $result")}
 protected companion object {
  const val TAG="MygsMatrix"
  private const val SCENE="MyGS Test Scene"
 }
}
