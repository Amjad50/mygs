package app.mygs.receiver.tv

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.unit.IntSize
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin
import kotlin.random.Random

class OledClockTest{
 private val frame=1/60f
 private val speed=46f
 // A clock with the date on a 1080p screen, its ink not in the middle of its box.
 private val room=clockRoom(1920f,1080f,IntSize(480,290),Rect(20f,50f,455f,280f))
 private fun atX(p:OledPath)=p.x==room.left||p.x==room.right
 private fun atY(p:OledPath)=p.y==room.top||p.y==room.bottom
 /** Past the way to the centre and the gentle start. */
 private fun moving(seed:Int)=OledPath(0f,speed,Random(seed)).also{p->repeat(400){p.step(frame,room)}}

 @Test fun theRoomEndsWhereTheInkTouchesTheScreen(){
  // The box's own place on the screen, then its ink's sides.
  val left=(1920-480)/2f;val top=(1080-290)/2f
  assertEquals(0f,left+room.left+20f);assertEquals(1920f,left+room.right+455f)
  assertEquals(0f,top+room.top+50f);assertEquals(1080f,top+room.bottom+280f)
 }
 @Test fun theClockGoesToTheCentreThenLeavesItGently(){
  val p=OledPath(8f,speed,Random(1))
  assertTrue(p.angle in 40.0..45.0)
  var last=p.x
  repeat(91){p.step(frame,room);assertTrue(p.x<=last&&p.x>=0f);assertEquals(p.x,p.y);last=p.x}
  assertEquals(0f,p.x)
  var way=0f
  repeat(300){val x=p.x;val y=p.y;p.step(frame,room);val now=hypot(p.x-x,p.y-y);assertTrue(now>=way-0.001f&&now-way<0.01f);way=now}
  assertEquals(speed*frame,way,0.001f)
 }
 @Test fun itStartsInEveryDirection(){
  assertEquals(4,(1..40).map{val p=moving(it);(p.x>0) to (p.y>0)}.toSet().size)
 }
 @Test fun itTouchesTheEdgesExactlyAndIsStraightBetweenThem(){
  val p=moving(2);val sides=mutableSetOf<String>()
  // An hour, at an uneven pace.
  repeat(60*60*60){i->
   val x=p.x;val y=p.y;val angle=Math.toRadians(p.angle);val dt=if(i%7==0)frame*2 else frame
   p.step(dt,room)
   assertTrue(p.x in room.left..room.right&&p.y in room.top..room.bottom)
   if(p.x==room.left)sides+="left";if(p.x==room.right)sides+="right";if(p.y==room.top)sides+="top";if(p.y==room.bottom)sides+="bottom"
   if(atX(p)||atY(p))return@repeat
   assertEquals(speed*dt*cos(angle).toFloat(),abs(p.x-x),0.001f);assertEquals(speed*dt*sin(angle).toFloat(),abs(p.y-y),0.001f)
  }
  assertEquals(4,sides.size)
 }
 @Test fun everyHitTurnsItALittleWithinTheLimits(){
  val p=moving(3);var hits=0;var aimed=0;var angle=p.angle;val seen=mutableListOf<Double>()
  while(hits<5000){
   p.step(0.1f,room)
   if(!atX(p)&&!atY(p)){assertEquals(angle,p.angle,0.0);continue}
   hits++;val by=abs(p.angle-angle);angle=p.angle;seen+=angle
   assertTrue(angle in 25.0..65.0);assertTrue(by<=8.0);if(by>4.0)aimed++
  }
  // It wanders over the whole range, and turns more than usual only now and then.
  assertTrue(seen.min()<30&&seen.max()>60);assertTrue(aimed in 1..hits/5)
 }
 @Test fun aCornerIsHitEveryFewMinutesAndSendsItBack(){
  var corners=0;var longest=0f
  // Ten hours, each with its own start.
  repeat(10){seed->
   val p=moving(100+seed);var since=0f
   repeat(60*60*60){
    val x=p.x;val y=p.y;p.step(frame,room);since+=frame
    if(atX(p)&&atY(p)){
     corners++;longest=maxOf(longest,since);since=0f
     val cx=p.x;val cy=p.y;p.step(frame,room)
     assertTrue((p.x-cx)*(cx-x)<0&&(p.y-cy)*(cy-y)<0)
    }
   }
   longest=maxOf(longest,since)
  }
  println("a corner every ${600f/corners} minutes, the longest wait ${longest/60} minutes")
  assertTrue("$corners",corners in 100..300);assertTrue("$longest",longest<30*60)
 }
 @Test fun aNewMinutesTextNeverMakesItJump(){
  val wide=Rect(room.left+25f,room.top,room.right-25f,room.bottom)
  // Between the edges nothing changes.
  val p=moving(4);val x=p.x;p.step(frame,wide);assertTrue(abs(p.x-x)<=speed*frame)
  // At an edge the text grows inwards: its side stays at the edge.
  while(!atX(p))p.step(frame,room)
  val right=p.x>0;p.step(frame,wide)
  assertEquals(if(right)wide.right else wide.left,p.x,speed*frame)
  assertTrue(p.x in wide.left..wide.right)
  // No room at all: it waits, and goes on once there is some.
  val at=p.x;p.step(frame,Rect.Zero);assertEquals(at,p.x);p.step(frame,wide);assertTrue(p.x!=at)
 }
}
