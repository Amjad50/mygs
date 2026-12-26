package app.mygs.core.library

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.mygs.core.join.CloseWay
import app.mygs.core.join.Roster
import app.mygs.core.join.closeGame
import app.mygs.core.join.closeUnpaired
import app.mygs.core.join.parseRoster
import app.mygs.core.join.swapPlayers
import org.json.JSONObject

/** What the hosts run now, and Close game and Swap players on them; [post] runs on the main thread. */
class Rosters(private val model:LibraryModel,private val post:(()->Unit)->Unit){
 /** The running game by host id, as [poll] last read it. */
 var all by mutableStateOf(mapOf<String,Roster>())
 /** Asks [hostId] for its running game, on the model's threads. */
 fun poll(hostId:String)=model.submit{
  val r=model.feature(hostId,"GET","/mygs/v1/controller-session")?.takeIf{it.status==200}?.let{parseRoster(JSONObject(String(it.body)))}
  post{all=if(r==null)all-hostId else all+(hostId to r)}
 }
 /** Close game: the game running on [hostId], whichever device shows it, over [live] when this one plays it; [done] gets null or why not. */
 fun close(hostId:String,live:CloseWay?=null,done:(String?)->Unit){
  val h=model.host(hostId)?:return closeUnpaired(live,done)
  // Shown as closed at once; the host's answer can take as long as its cloud saves.
  val game=model.views.firstOrNull{it.host.id==hostId}?.games?.firstOrNull{it.isPlaying}?.name.orEmpty()
  model.closed(hostId);all=all-hostId
  closeGame(h,game,live){why->if(why!=null)model.closeFailed(hostId) else model.refresh();done(why);poll(hostId)}
 }
 /** Swap players [a] and [b] of the game running on [hostId], as of its last roster; [done] gets null or why not. */
 fun swap(hostId:String,a:Int,b:Int,done:(String?)->Unit){
  val h=model.host(hostId)?:return done("The host is no longer paired")
  val r=all[hostId]?:return done("The game is no longer running")
  swapPlayers(h,r,a,b){done(it);poll(hostId)}
 }
}
