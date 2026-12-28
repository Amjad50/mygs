package app.mygs.receiver

import org.junit.Assert.*
import org.junit.Test
import java.io.File

/** Fire TV and Google TV boxes must be able to install and list the TV APK: nothing they lack is required. */
class ManifestReadinessTest {
 private val root=File(System.getProperty("user.dir"))
 // The manifests that merge into the APK (:core and :ui-common are empty).
 private val app=File(root,"src/main/AndroidManifest.xml").readText()
 private val merged=app+File(root,"../receiver/src/main/AndroidManifest.xml").readText()

 @Test fun no_hardware_or_software_feature_is_required() {
  val features=Regex("<uses-feature[^>]*>").findAll(merged).map{it.value}.toList()
  assertTrue(features.isNotEmpty())
  for(f in features) assertTrue("required: $f",f.contains("android:required=\"false\""))
  // Features a permission or the landscape activity would otherwise imply as required.
  for(name in listOf("touchscreen","wifi","bluetooth","usb.host","screen.landscape","microphone"))
   assertTrue("android.hardware.$name is not declared",features.any{it.contains("\"android.hardware.$name\"")})
  assertTrue(features.any{it.contains("\"android.software.leanback\"")})
  // RECORD_AUDIO is for Settings' Microphone; the microphone feature above stays optional.
  assertFalse("the TV APK asks for no camera",Regex("permission\\.CAMERA").containsMatchIn(merged))
 }

 @Test fun the_tv_home_screen_can_list_the_app() {
  assertTrue(app.contains("android:banner=\"@drawable/tv_banner\""))
  assertTrue(File(root,"src/main/res").walk().any{it.nameWithoutExtension=="tv_banner"})
  assertTrue(app.contains("android.intent.category.LEANBACK_LAUNCHER\"/></intent-filter>"))
 }

 @Test fun no_build_file_depends_on_play_services() {
  // Fire OS has no Play services.
  for(module in listOf("tv","phone","core","ui-common","receiver")){
   val gradle=File(root,"../$module/build.gradle").readText()
   assertFalse("$module uses Play services",Regex("com\\.google\\.android\\.(gms|play)|firebase").containsMatchIn(gradle))
  }
 }

 @Test fun a_web_page_cannot_open_a_play_link() {
  // Shortcuts and home programs send explicit intents with the install's key (LinkKey): no filter lets a browser or another app send one.
  assertFalse(app.contains("android:scheme=\"mygs\""))
  assertFalse(merged.contains("android.intent.category.BROWSABLE"))
 }
 @Test fun launcherIsItsOwnApp() {
  val gradle=File(root,"build.gradle").readText()
  val launcher=Regex("launcher\\s*\\{[^}]*\\}").find(gradle)?.value?:""
  assertTrue("launcher flavor",launcher.contains("applicationId 'app.mygamestation.launcher'"))
  val tv=Regex("\\btv\\s*\\{[^}]*\\}").find(gradle)?.value?:""
  assertTrue("tv flavor",tv.isNotEmpty()&&!tv.contains("applicationId"))
  assertTrue(gradle.contains("applicationId 'app.mygamestation.tv'"))
 }

 @Test fun the_launcher_can_see_androids_screensaver_page() {
  // Without it Android 11 and later say that no TV has the page.
  val launcher=File(root,"src/launcher/AndroidManifest.xml").readText()
  assertTrue(launcher.contains("<queries><intent><action android:name=\"android.settings.DREAM_SETTINGS\"/></intent></queries>"))
 }

 @Test fun only_the_launcher_comes_back_after_its_update() {
  val back="<receiver android:name=\".tv.BackAfterUpdate\" android:exported=\"false\">\n   <intent-filter><action android:name=\"android.intent.action.MY_PACKAGE_REPLACED\"/>"
  assertTrue(File(root,"src/launcher/AndroidManifest.xml").readText().contains(back))
  // Android refuses it to an app that is not the TV's home screen.
  assertFalse(app.contains("BackAfterUpdate"))
 }

 @Test fun launcherIsHome() {
  val m=File(root,"src/launcher/AndroidManifest.xml").readText()
  assertTrue(m.contains(".tv.TvActivity"))
  assertTrue(m.contains("android.intent.category.HOME"))
  assertTrue(m.contains("android.intent.category.DEFAULT"))
  assertTrue(m.contains("android:label=\"MyGS Launcher\""))
  assertFalse("MyGS TV is not a home app",Regex("<intent-filter>.*?</intent-filter>").findAll(app).any{it.value.contains("category.HOME")})
 }
}
