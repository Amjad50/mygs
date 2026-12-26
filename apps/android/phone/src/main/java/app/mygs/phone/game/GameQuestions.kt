package app.mygs.phone.game

import androidx.compose.runtime.Composable
import app.mygs.core.library.*
import app.mygs.core.library.LAUNCHER_ADD
import app.mygs.core.library.LAUNCHER_OWN_COPY
import app.mygs.core.library.LauncherNeeded
import app.mygs.core.stream.Phase
import app.mygs.phone.Confirm
import app.mygs.phone.PhoneApp
import app.mygs.ui.ChoiceKind

/** The host's missing-launcher question: [answer] gets add or own_copy, null for Not now. */
@Composable
internal fun LauncherDialog(app:PhoneApp,game:Game,q:LauncherNeeded,answer:(String?)->Unit){
 ChoiceSheet(app,game,q.question,"",listOf(
  SheetChoice("↓","Install add-on","",ChoiceKind.PRIMARY){answer(LAUNCHER_ADD)},
 )+listOfNotNull(
  if(q.ownCopy)SheetChoice("▶","Use the game's own copy","",ChoiceKind.PLAIN){answer(LAUNCHER_OWN_COPY)} else null,
  SheetChoice("←","Not now","",ChoiceKind.PLAIN){answer(null)},
 )){answer(null)}
}

@Composable
internal fun TakeOverDialog(app:PhoneApp,prompt:Phase.Asking,answer:(Boolean)->Unit,watch:()->Unit={}){
 val waiting=prompt.waiting
 val title=if(waiting)"${prompt.runningGame} is still running" else "${prompt.runningGame} is playing on ${prompt.device}"
 val from=if(waiting)"Close it to start ${prompt.game.name}" else "Moves from ${prompt.device} to this phone"
 ChoiceSheet(app,prompt.game,title,from,listOf(
  if(waiting)SheetChoice("✕",prompt.confirmLabel,"${prompt.runningGame} closes. Unsaved progress may be lost.",ChoiceKind.DANGER){answer(true)}
  else SheetChoice("⇄",prompt.confirmLabel,"Keeps playing where you are. ${prompt.device}'s stream stops.",ChoiceKind.PRIMARY){answer(true)},
 )+listOfNotNull(
  if(prompt.canWatch)SheetChoice("◉",prompt.watchLabel,if(prompt.joinable)"${prompt.device} keeps playing. You join beside it." else "${prompt.device} keeps playing. No controls here.",ChoiceKind.PLAIN){watch()} else null,
  SheetChoice("←","Not now","Nothing changes.",ChoiceKind.PLAIN){answer(false)},
 ),safe=waiting&&!Confirm.TAKE_OVER.onAction){answer(false)}
}
