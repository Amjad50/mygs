package app.mygs.phone.play

import app.mygs.core.settings.ClientSettings
import app.mygs.core.settings.FakePrefs
import app.mygs.phone.saveLive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** A live pick becomes the playing game's own value, never one of Settings' (a game continued from another device plays on those). */
class LiveSaveTest {
 @Test fun a_live_pick_is_the_games_own_or_kept_nowhere(){
  val pick=mapOf<String,Any?>("display.resolution" to "1280x720")
  val general=ClientSettings(FakePrefs());val game=ClientSettings(FakePrefs())
  saveLive(general,general,pick)
  assertNull(general.exactResolution)
  saveLive(game,general,pick)
  assertEquals("1280x720",game.exactResolution)
  assertNull(general.exactResolution)
 }
}
