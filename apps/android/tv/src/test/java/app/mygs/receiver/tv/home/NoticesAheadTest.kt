package app.mygs.receiver.tv

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class NoticesAheadTest {
 /** How long the wait takes from [start] with a key held until [heldUntil] and last pressed at [lastMove]. */
 private fun waited(start:Long,heldUntil:Long,lastMove:Long):Long=runBlocking{
  var now=start
  awaitKeysQuiet({now<heldUntil},{now-lastMove}){now+=it}
  now-start
 }

 @Test fun waitsForTheHeldKeyAndAQuietSecond(){
  assertEquals(0L,waited(start=4_000,heldUntil=0,lastMove=0))
  assertEquals(700L,waited(start=4_000,heldUntil=0,lastMove=3_700))
  assertEquals(2_000L,waited(start=4_000,heldUntil=6_000,lastMove=3_000))
 }
}
