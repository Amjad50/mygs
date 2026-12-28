package app.mygs.receiver.tv

import android.view.MotionEvent
import androidx.compose.runtime.snapshots.Snapshot
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Delay
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.launch
import org.junit.Assert.*
import org.junit.Test
import kotlin.coroutines.CoroutineContext

class OwnScreensaverTest {
 /** A clock that moves only when told: what waits runs at its time. */
 @OptIn(InternalCoroutinesApi::class)
 private class Clock:CoroutineDispatcher(),Delay{
  var now=0L
  private val work=ArrayList<Pair<Long,Runnable>>()
  override fun dispatch(context:CoroutineContext,block:Runnable){work+=now to block}
  override fun scheduleResumeAfterDelay(timeMillis:Long,continuation:CancellableContinuation<Unit>){work+=now+timeMillis to Runnable{continuation.resumeWith(Result.success(Unit))}}
  fun pass(ms:Long=0){
   val end=now+ms
   while(true){Snapshot.sendApplyNotifications();val next=work.filter{it.first<=end}.minByOrNull{it.first}?:break;work-=next;now=maxOf(now,next.first);next.second.run()}
   now=end
  }
 }
 private val min=60_000L
 private val clock=Clock()
 private var after=5*min
 private var free=androidx.compose.runtime.mutableStateOf(true)
 private val saver=OwnScreensaver{clock.now}.apply{used=true;front=true}
 private val shown get()=saver.since!=null
 private fun start(){CoroutineScope(clock).launch{saver.run({after},{free.value})};clock.pass()}
 private fun press(code:Int=A):List<Boolean> =listOf(saver.key(code,true,0),saver.key(code,false,0)).also{clock.pass()}
 private fun stick(x:Float,device:Int=1)=saver.axes(device,FloatArray(OwnScreensaver.AXES.size).also{it[0]=x})

 @Test fun it_starts_after_the_time_without_input_and_again_after_it_ended(){
  start();clock.pass(5*min-1);assertFalse(shown);clock.pass(1);assertTrue(shown)
  assertEquals("counted from its start",5*min,saver.since)
  press();assertFalse(shown);clock.pass(5*min-1);assertFalse(shown);clock.pass(1);assertTrue(shown)
 }
 @Test fun every_input_starts_the_time_again_and_a_trembling_stick_is_none(){
  start();clock.pass(4*min);press();clock.pass(4*min);assertFalse(stick(1f));clock.pass(4*min);assertFalse(shown)
  assertFalse(stick(0.05f));clock.pass(4*min);assertFalse(stick(-0.05f));clock.pass(min);assertTrue(shown)
  assertTrue(stick(0.1f));clock.pass();assertTrue("a tremble does not end it",shown)
 }
 @Test fun off_a_game_another_screen_or_a_tv_with_androids_page_never_shows_it(){
  after=0;start();clock.pass(60*min);assertFalse(shown)
  after=5*min;free.value=false;clock.pass(60*min);assertFalse("a game",shown)
  free.value=true;saver.front=false;clock.pass(60*min);assertFalse("another app",shown)
  saver.front=true;clock.pass(5*min-1);assertFalse("back: the time starts again",shown);clock.pass(1);assertTrue(shown)
  free.value=false;clock.pass();assertFalse("a game starts",shown)
  free.value=true;saver.used=false;clock.pass(60*min);assertFalse(shown)
 }
 @Test fun a_changed_time_counts_at_once(){
  val chosen=androidx.compose.runtime.mutableStateOf(30*min)
  CoroutineScope(clock).launch{saver.run({chosen.value},{true})};clock.pass(3*min)
  chosen.value=2*min;clock.pass(2*min-1);assertFalse(shown);clock.pass(1);assertTrue(shown)
 }
 @Test fun the_press_that_ends_it_is_swallowed_whole_and_the_next_is_not(){
  start();clock.pass(5*min)
  assertTrue(saver.key(A,true,0));clock.pass(600);assertFalse(shown)
  assertTrue("its repeats",saver.key(A,true,1));assertTrue("its release",saver.key(A,false,0))
  assertEquals(listOf(false,false),press())
 }
 @Test fun a_press_whose_release_never_came_does_not_eat_the_next_one(){
  start();clock.pass(5*min);assertTrue(saver.key(A,true,0));clock.pass(1000)
  assertEquals(listOf(false,false),press())
  clock.pass(5*min);assertTrue(saver.key(A,true,0));saver.lost();assertFalse(saver.key(A,false,0))
 }
 @Test fun one_button_sent_as_a_key_and_an_axis_is_one_press(){
  start();clock.pass(5*min)
  assertTrue(stick(1f));assertTrue("the same press as a key",saver.key(L2,true,0));clock.pass(1000)
  assertTrue(stick(0.9f));assertTrue(saver.key(L2,false,0));assertTrue("back at rest",stick(0f));assertFalse(stick(1f))
  stick(0f);clock.pass(5*min);assertTrue(saver.key(L2,true,0));clock.pass(1000);assertTrue("the same press as an axis",stick(1f))
 }
 @Test fun a_stick_that_rests_off_its_middle_is_not_swallowed_for_ever(){
  start();clock.pass(5*min);assertTrue(stick(-1f));clock.pass(1000);assertTrue(stick(-1f))
  clock.pass(OwnScreensaver.STUCK_MS);assertFalse(stick(-1f));clock.pass(5*min);assertTrue(shown);stick(-1f);clock.pass();assertTrue("at rest there",shown)
 }
 @Test fun a_touch_ends_it_and_is_swallowed_to_its_end(){
  start();assertFalse(saver.touch(MotionEvent.ACTION_DOWN));clock.pass(5*min)
  for(a in listOf(MotionEvent.ACTION_DOWN,MotionEvent.ACTION_MOVE,MotionEvent.ACTION_UP))assertTrue(saver.touch(a))
  clock.pass(1000);assertFalse(shown);assertFalse(saver.touch(MotionEvent.ACTION_DOWN))
 }
 @Test fun a_click_that_first_moves_the_pointer_is_swallowed_too(){
  start();clock.pass(5*min);assertTrue(saver.wake());assertTrue(saver.touch(MotionEvent.ACTION_DOWN));assertTrue(saver.touch(MotionEvent.ACTION_UP))
  clock.pass(1000);assertFalse(saver.touch(MotionEvent.ACTION_DOWN))
 }
 @Test fun back_is_held_from_the_press_that_ends_it_to_its_release(){
  start();clock.pass(5*min);assertFalse(saver.backHeld)
  assertTrue(saver.key(4,true,0));assertTrue(saver.backHeld);assertTrue(saver.key(4,false,0));assertFalse(saver.backHeld)
  press(4);assertFalse(saver.backHeld)
 }
 @Test fun home_only_ends_it(){
  assertFalse(saver.wake());start();clock.pass(5*min);assertTrue(saver.wake());clock.pass();assertFalse(shown);assertFalse(saver.wake())
 }
 private companion object{const val A=96;const val L2=104}
}
