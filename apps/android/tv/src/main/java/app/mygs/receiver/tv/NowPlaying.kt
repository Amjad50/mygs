package app.mygs.receiver.tv

import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.*
import app.mygs.core.join.Roster
import app.mygs.ui.PlayerSeats
import app.mygs.ui.SeatSizes

// The TV's now-playing parts: the desktop's NowPlaying.svelte.

/** Which seat has focus after seat [i] gained or lost it: a seat that lost it does not clear the one that has it now. */
internal fun seatHeld(now:Int?,i:Int,focused:Boolean)=if(focused)i else now.takeUnless{it==i}

/** The four seats on the TV: Left and Right move between taken ones, LB and RB move a player. An empty seat is open: a TV joins by playing here. */
@Composable
fun TvSeats(roster:Roster,move:(Int,Int)->Unit){
 val nav=LocalNav.current
 DisposableEffect(nav){onDispose{nav.seat=null}}
 PlayerSeats(roster,SeatSizes.TV,empty="Open",seat={i,p->
  // Kept on an empty seat too: a player who leaves takes the focus and the seat's hold on LB and RB along.
  val held=Modifier.onFocusChanged{nav.seat=seatHeld(nav.seat,i,it.isFocused)}
  if(p==null)held
  else held.onPreviewKeyEvent{
   if(it.type!=KeyEventType.KeyUp)false
   else when(it.key){Key.ButtonL1->{if(p.player>1)move(p.player,p.player-1);true};Key.ButtonR1->{if(p.player<4)move(p.player,p.player+1);true};else->false}
  }.tvFocus({},radius=Tv.CardRadius,grow=0.04f,kind=FocusLook.ROW)
 })
}
