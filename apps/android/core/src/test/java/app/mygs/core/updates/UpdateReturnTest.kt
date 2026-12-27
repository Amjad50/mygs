package app.mygs.core.updates

import app.mygs.core.settings.FakePrefs
import org.junit.Assert.*
import org.junit.Test

class UpdateReturnTest {
 private val prefs=FakePrefs()
 /** Each reads the prefs alone, as the new version does. */
 private fun version()=UpdateReturn(prefs)

 @Test fun the_new_version_comes_back_once_when_the_old_one_was_in_front_just_now(){
  version().inFront(5_000);version().inFront(6_000)
  assertTrue(version().take(9_000))
  assertFalse("a later update by somebody else",version().take(9_500))
 }
 @Test fun it_stays_away_when_the_person_left_or_nobody_pressed_update(){
  assertFalse("installed from outside",version().take(9_000))
  version().inFront(5_000);version().left()
  assertFalse(version().take(5_100))
 }
 @Test fun an_old_note_brings_nothing_back(){
  version().inFront(5_000)
  assertFalse(version().take(5_001+UpdateReturn.FRESH_MS))
  version().inFront(5_000)
  assertTrue(version().take(5_000+UpdateReturn.FRESH_MS))
  version().inFront(900_000)
  assertFalse("the TV was started again since",version().take(8_000))
 }
}
