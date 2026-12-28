package app.mygs.phone

import org.junit.Assert.*
import org.junit.Test
import java.io.File

/** A Chromebook or a tablet without a touchscreen or Wi-Fi must be able to install our own APK and resize it; a store's build needs the touchscreen. */
class ManifestReadinessTest {
 private val app=File(System.getProperty("user.dir"),"src/main/AndroidManifest.xml").readText()
 // What the build made of every manifest, the libraries' too.
 private val merged=File(System.getProperty("mergedManifest")!!).readText()

 @Test fun only_a_stores_build_requires_a_feature_and_it_keeps_tvs_out() {
  val features=Regex("<uses-feature[^>]*>").findAll(merged).map{it.value}.toList()
  fun name(f:String)=Regex("android:name=\"([^\"]*)\"").find(f)?.groupValues?.get(1)?:f
  // A feature without android:required is required.
  val required=features.filterNot{it.contains("android:required=\"false\"")}.map(::name)
  assertEquals(if(BuildConfig.UPDATES)emptyList<String>() else listOf("android.hardware.touchscreen"),required)
  // Features a permission or the landscape activity would otherwise imply as required.
  for(name in listOf("touchscreen","wifi","bluetooth","usb.host","screen.landscape"))
   assertTrue("android.hardware.$name is not declared",features.any{it.contains("\"android.hardware.$name\"")})
 }

 @Test fun the_window_resizes_and_keeps_its_state_with_a_keyboard_or_mouse() {
  assertTrue(app.contains("android:resizeableActivity=\"true\""))
  val changes=Regex("android:configChanges=\"([^\"]*)\"").find(app)!!.groupValues[1].split("|")
  for(change in listOf("screenSize","smallestScreenSize","screenLayout","keyboard","keyboardHidden","navigation"))
   assertTrue("configChanges lacks $change",change in changes)
 }

 @Test fun a_web_page_cannot_open_a_play_link() {
  // Shortcuts and home programs send explicit intents with the install's key (LinkKey): no filter lets a browser or another app send one.
  assertFalse(app.contains("android:scheme=\"mygs\""))
  assertFalse(merged.contains("android.intent.category.BROWSABLE"))
 }
}
