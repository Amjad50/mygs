package app.mygs.receiver.tv

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.tween
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.mygs.ui.MygsColors
import app.mygs.ui.ControlSizes
import app.mygs.ui.MygsType

/** The MyGS tokens (docs/design.md section 8) for the TV. */
object Tv:MygsType(){
 // Colours are the shared tokens; sizes and type are the TV's 10-foot ones.
 val Background=MygsColors.Background
 val Surface=MygsColors.Surface
 val Raised=MygsColors.Raised
 val Line=MygsColors.Line
 val Foreground=MygsColors.Foreground
 val Muted=MygsColors.Muted
 val Accent=MygsColors.Accent
 val AccentSoft=MygsColors.AccentSoft
 val Danger=MygsColors.Danger
 val DangerFill=MygsColors.DangerFill
 val Scrim=MygsColors.Scrim
 val Ok=MygsColors.Ok
 val Warn=MygsColors.Warn
 val OnAccent=MygsColors.OnAccent
 val Favorite=MygsColors.Favorite
 /** Device and controller cards: a little rounder than [CardRadius], as the app and input tiles ([TILE_SHARE]). */
 val TileRadius=12.dp
 /** The corner of app and input tiles as a share of their short side: rounder than the game covers beside them. */
 const val TILE_SHARE=0.11f
 /** Screen edges: modern TVs do not overscan, so a small margin is enough. */
 val SafeX=24.dp
 val SafeY=20.dp
 /** Where every screen's content starts from the screen's left edge (the Shelf's hero column), so left edges line up. */
 val ContentStart=48.dp
}

/** The setting controls' sizes on the TV. */
val TvControls=ControlSizes(rowHeight=48.dp,rowPadding=16.dp,rowGrow=0.01f,radius=Tv.ControlRadius,cardRadius=Tv.CardRadius,
 row=Tv.Row,section=Tv.ScreenTitle,infoTitle=Tv.ItemTitle,infoText=Tv.Row.copy(color=Tv.Muted,lineHeight=21.sp),caption=Tv.Caption,hint=Tv.Hint,
 sectionIcon=18.dp,choiceMax=200.dp,linkMax=260.dp,sliderWidth=132.dp,sliderValue=84.dp,switchWidth=44.dp,switchHeight=24.dp,knob=18.dp,
 menuItem=40.dp,logo=26.dp)

/**
 * Motion tokens (docs/design.md section 9): one soft ease-out, four durations. Slower than before: focus lifts in at [FOCUS] and settles out at [PEER]; rows, the page's vertical moves and drill-ins take [DRILL].
 */
object Motion {
 const val START_X1=0.22f
 const val START_Y1=0.8f
 const val START_X2=0.24f
 const val START_Y2=1f
 val Easing=CubicBezierEasing(START_X1,START_Y1,START_X2,START_Y2)
 val MICRO=160
 val FOCUS=220
 val PEER=300
 val DRILL=340
 /** Startup uses the shared 120 ms and 220 ms tokens in both flavors. */
 fun <T> startFade(reduced:Boolean=false):FiniteAnimationSpec<T> = tween(startFadeMs(reduced),easing=Easing)
 fun startFadeMs(reduced:Boolean)=if(reduced)120 else 220
 fun <T> startReveal(reduced:Boolean):FiniteAnimationSpec<T> = tween(if(reduced)120 else 260,easing=Easing)
 fun <T> micro():FiniteAnimationSpec<T> = tween(MICRO,easing=Easing)
 fun <T> focus():FiniteAnimationSpec<T> = tween(FOCUS,easing=Easing)
 fun <T> peer():FiniteAnimationSpec<T> = tween(PEER,easing=Easing)
 fun <T> drill():FiniteAnimationSpec<T> = tween(DRILL,easing=Easing)
 /** A page's own move ([DRILL]); while a held key repeats ([TvUi.fastMove]) each newer target is reached at [MICRO]. */
 fun <T> page(fast:Boolean):FiniteAnimationSpec<T> = tween(pageMs(fast),easing=Easing)
 /** How long [page] runs. */
 fun pageMs(fast:Boolean)=if(fast)MICRO else DRILL
}
