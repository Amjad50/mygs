package app.mygs.receiver.tv

import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalFontFamilyResolver
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntSize
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.random.Random

/**
 * OLED mode's clock, as px from the screen's centre: from [start], where it stood, to the centre, then off gently at [speed]
 * px/s in straight lines between the edges like the old DVD logo. Each edge turns it a little by chance, and now and then it
 * aims for a corner.
 */
internal class OledPath(private val start:Float,private val speed:Float,private val random:Random=Random.Default){
 var x by mutableFloatStateOf(start);private set
 var y by mutableFloatStateOf(start);private set
 /** Degrees between the line and the screen's long edge. */
 var angle=random.nextDouble(40.0,45.0);private set
 private var run=0f
 private var centred=false
 private var right=random.nextBoolean()
 private var down=random.nextBoolean()
 // In doubles: thousands of small steps still end in the corner aimed for.
 private var px=0.0
 private var py=0.0
 /** The next frame, [seconds] later. [room] is where the clock may stand: at its sides the clock touches the screen's edges. */
 fun step(seconds:Float,room:Rect){
  run+=seconds
  if(!centred){
   val t=(run/CENTRE_S).coerceAtMost(1f)
   x=start*(1-t*t*(3-2*t));y=x;centred=t==1f
   return
  }
  val way=speed*seconds*((run-CENTRE_S)/GATHER_S).coerceAtMost(1f)
  if(room.isEmpty||way<=0f)return
  // Wider text at an edge grows inwards from it.
  px=px.coerceIn(room.left.toDouble(),room.right.toDouble());py=py.coerceIn(room.top.toDouble(),room.bottom.toDouble())
  val vx=way*cos(Math.toRadians(angle));val vy=way*sin(Math.toRadians(angle))
  val toX=if(right)room.right-px else px-room.left;val toY=if(down)room.bottom-py else py-room.top
  // It stops at the edge for this frame, so it is seen touching it.
  val part=min(1.0,min(toX/vx,toY/vy))
  px+=vx*part*(if(right)1 else -1);py+=vy*part*(if(down)1 else -1)
  if(part<1.0){
   if(toX-vx*part<NEAR){px=(if(right)room.right else room.left).toDouble();right=!right}
   if(toY-vy*part<NEAR){py=(if(down)room.bottom else room.top).toDouble();down=!down}
   turn(room)
  }
  x=px.toFloat();y=py.toFloat()
 }
 private fun turn(room:Rect){
  val corner=Math.toDegrees(atan2(abs((if(down)room.bottom else room.top)-py),abs((if(right)room.right else room.left)-px)))
  if(corner in FLATTEST..STEEPEST&&abs(corner-angle)<=AIM&&random.nextFloat()<AIM_CHANCE){angle=corner;return}
  val by=random.nextDouble(-TURN,TURN)
  angle=if(angle+by in FLATTEST..STEEPEST)angle+by else angle-by
 }
 companion object{
  const val CENTRE_S=1.5f;const val GATHER_S=4f
  const val FLATTEST=25.0;const val STEEPEST=65.0
  const val TURN=4.0
  /** How far it turns to aim, and how often it takes the chance: a corner every few minutes. */
  const val AIM=8.0;const val AIM_CHANCE=0.35f
  /** Within this many px of the second edge is a corner too. */
  const val NEAR=0.5
 }
}

/** Where a clock of [size] may stand on a [w] by [h] screen, as px from the centre, for its [ink] to stay on the screen and touch every edge. */
internal fun clockRoom(w:Float,h:Float,size:IntSize,ink:Rect):Rect{
 val left=(w-size.width)/2;val top=(h-size.height)/2
 return Rect(-left-ink.left,-top-ink.top,w-left-ink.right,h-top-ink.bottom)
}

/** What the clock really draws, without the empty space of its lines, in px of its own box. */
internal class ClockInk{
 class Part{var at by mutableStateOf<Offset?>(null);var own by mutableStateOf<Rect?>(null)}
 val parts=mutableStateListOf<Part>()
 var box:LayoutCoordinates?=null
 val bounds:Rect? get()=parts.mapNotNull{p->p.at?.let{p.own?.translate(it)}}
  .reduceOrNull{a,b->Rect(min(a.left,b.left),min(a.top,b.top),max(a.right,b.right),max(a.bottom,b.bottom))}
}

/** Counts this item's ink, given by [part], into [ink]. */
internal fun Modifier.inked(ink:ClockInk,part:ClockInk.Part)=composed{
 DisposableEffect(ink,part){ink.parts+=part;onDispose{ink.parts-=part}}
 onPlaced{c->part.at=ink.box?.localPositionOf(c,Offset.Zero)}
}

@Composable
internal fun InkText(ink:ClockInk,text:String,style:TextStyle){
 val part=remember{ClockInk.Part()}
 val fonts=LocalFontFamilyResolver.current
 BasicText(text,Modifier.inked(ink,part),style=style,onTextLayout={l->
  part.own=glyphBounds(l,fonts.resolve(style.fontFamily,style.fontWeight?:FontWeight.Normal).value as Typeface)
 })
}

/** The drawn letters of one line of text, in px of its box. */
private fun glyphBounds(l:TextLayoutResult,font:Typeface):Rect?{
 val text=l.layoutInput.text.text
 val paint=Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply{typeface=font;textSize=with(l.layoutInput.density){l.layoutInput.style.fontSize.toPx()}}
 val path=Path().also{paint.getTextPath(text,0,text.length,l.getLineLeft(0),l.firstBaseline,it)}
 val r=RectF().also{path.computeBounds(it,true)}
 return if(r.isEmpty)null else Rect(r.left,r.top,r.right,r.bottom)
}
