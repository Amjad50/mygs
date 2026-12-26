package app.mygs.ui

import app.mygs.core.stream.StreamPlayer
import app.mygs.core.panel.showingNow
import app.mygs.core.panel.PlayRow
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import app.mygs.core.asks.AskCenter
import app.mygs.core.library.*
import app.mygs.core.panel.*
import app.mygs.core.settings.GameStreamSettings
import app.mygs.core.settings.HostGameValues

/**
 * One of a game's own rows in its panel, with its note, and under it Changed for this game with Reset, which puts back the
 * general setting, or Default. [rebuilt] runs after a reset of a value this device keeps.
 */
@Composable
fun GameSettingRow(row:PlayRow,title:Title,game:Game,games:GameStreamSettings,values:HostGameValues,rebuilt:()->Unit){
 val hint=LocalControls.current.sizes.hint;val inset=Modifier.padding(start=12.dp)
 SpecControl(row.spec)
 row.note?.let{CText(it,hint,inset,2)}
 val changed=when(row.key){PAD_ROW->values.controllerTypeChanged(game);LAYOUT_ROW->values.layoutChanged(game);else->games.custom(title,row.key)}
 if(changed)LinkRow("Changed for this game","Reset"){when(row.key){
  PAD_ROW->values.changeControllerType(game,null)
  LAYOUT_ROW->values.changeLayout(game,null)
  else->{values.reset(title,game,row.key);rebuilt()}
 }}
 else CText("Default",hint,inset)
}

/** What an uninstall loses, worded as on the desktop. */
const val UNINSTALL_LOST="Setup changes are lost. Mods and other files you added stay."

/** How an app draws [MaintenanceRows]: the heading of a running job, the uninstall question, and its rows, headings (the first sits at the top) and windows. */
class MaintenanceLook(
 val job:String,val uninstall:String,
 val row:@Composable (label:String,value:String,ink:Color,onClick:()->Unit)->Unit,val busy:@Composable (label:String)->Unit,
 val heading:@Composable (text:String,first:Boolean)->Unit,
 val confirm:@Composable (question:String,action:String,danger:Boolean,lines:List<String>,cancel:String,close:()->Unit,accept:()->Unit)->Unit,
)

/** The installation's job on its host, Uninstall when the copy can go, then Hide or Show (every game has it). */
@Composable
fun MaintenanceRows(model:LibraryModel,asks:AskCenter,title:Title,game:Game,target:PageTarget,data:GamePanelData,look:MaintenanceLook){
 val cue=LocalControls.current.cue;val ink=MygsColors.Foreground
 val listed=jobFor(game,model.jobs(game.hostId))
 // Uninstalling shows at once after the confirmation and while the host's job runs, in place of Uninstall.
 val removing=uninstalling(game,listed,model.uninstallAsked(game))
 val job=listed?.takeIf{it.id.isNotEmpty()&&model.online(game.hostId)&&it.kind!="uninstall"}
 val actions=job?.let(::coverJobActions)?.takeIf{it.toggle!=null||it.cancel}
 if(job!=null&&actions!=null){
  look.heading(job.extension?.let{job.displayTitle}?:look.job,true)
  val status=coverStatus(job).let{s->listOfNotNull(s.label,s.percent?.takeUnless{s.busy}?.let{"$it%"}).joinToString(" ")}
  actions.toggle?.let{look.row(it,status,ink){data.job(target,if(it=="Pause")"pause" else "resume",job)}}
  // Cancel asks first, about this job only: one that ended or was replaced takes its question with it.
  var cancelling by remember(game.hostId,job.id){mutableStateOf(false)}
  if(actions.cancel)look.row("Cancel",if(actions.toggle==null)status else "",ink){cancelling=true}
  if(cancelling&&actions.cancel){
   val words=cancelWords(job)
   look.confirm("Cancel ${title.name}?",words.cancel,false,emptyList(),words.keep,{cancelling=false}){cancelling=false;data.job(target,"cancel",job)}
  }
 }
 // Uninstall asks first; focus starts on Cancel, as on the desktop.
 var asking by remember(game.hostId,game.id){mutableStateOf(false)}
 val removable=!removing&&canUninstall(game,listed,model.online(game.hostId))
 if(removable||removing)look.heading("Installation",actions==null)
 if(removing)look.busy("Uninstalling")
 else if(removable)look.row("Uninstall","",MygsColors.Danger){asking=true}
 // A dialog hidden because the copy stopped qualifying must not come back by itself.
 LaunchedEffect(removable){if(!removable)asking=false}
 if(asking&&removable)look.confirm(look.uninstall,"Uninstall",true,listOf(UNINSTALL_LOST),"Cancel",{asking=false}){
  asking=false
  // A second send is refused: the row turns into Uninstalling until the job ends or the host says no.
  model.askUninstall(game)
  // The host may ask about the saves it cannot simply remove: read now, its window opens over this panel.
  data.uninstall(target,game){ok->if(ok)asks.askAbout(game.hostId,game.id) else model.uninstallAskEnded(game)}
 }
 look.heading("Library",actions==null&&!removable&&!removing)
 // Hide and Show act on the whole title (every copy), as on the desktop.
 look.row(if(title.hidden)"Show" else "Hide","",ink){
  model.mark(title,hidden=!title.hidden){who->data.note="$who could not save it";cue(Cue.ERROR)}
 }
}

/** One row of the in-game panel; Frame rate says the rate presented now beside its name. It reads that itself, so each second redraws this row alone. */
@Composable
fun PlayRowControl(row:PlayRow,player:StreamPlayer)=SpecControl(if(row.key=="picture:fps")row.spec.showingNow(player.perf?.fps) else row.spec)
