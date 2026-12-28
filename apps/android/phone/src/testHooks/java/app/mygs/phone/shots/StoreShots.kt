package app.mygs.phone.shots

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.BitmapDrawable
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import app.mygs.core.stream.Phase
import app.mygs.core.stream.StreamFacts
import app.mygs.core.stream.StreamSetup
import app.mygs.core.virtual.ControllerChoice
import app.mygs.core.virtual.OnScreen
import app.mygs.core.virtual.Template
import app.mygs.core.virtual.newController
import app.mygs.core.virtual.setGameDefault
import app.mygs.phone.Route
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * The pictures of the app's store page: its own screens with the invented games ([Invented]) and no store's mark, real device's
 * name or real game. One class per size, drawn as [ScreenShots] are; a store takes them as they are (24-bit, no transparency).
 */
@RunWith(org.robolectric.RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk=[35],application=Application::class,shadows=[PageCopy::class])
abstract class StoreShots(private val set:String,private val size:String,private val wide:Boolean){
 private val failed=mutableListOf<String>()
 private fun shot(name:String,world:World,act:Stage.()->Unit={}){
  var stage:Stage?=null
  try{
   stage=Stage.open(world,size,"en",motion=true)
   // The ready-made controllers carry a maker's name.
   val own=newController(Template.XBOX,"Driving");stage.app.virtuals.save(own);stage.app.model.titles.forEach{setGameDefault(stage.app.virtuals,it,own.id)}
   stage.act();settle(600,6)
   val seen=stage.bitmap()
   val out=Bitmap.createBitmap(seen.width,seen.height,Bitmap.Config.ARGB_8888)
   Canvas(out).apply{drawColor(android.graphics.Color.BLACK);drawBitmap(seen,0f,0f,null)};seen.recycle();out.setHasAlpha(false)
   out.save(File(System.getProperty("joinShots")?:"build/screen-shots","$set/$name.png"))
  }catch(e:Throwable){failed+="$name: ${generateSequence(e){it.cause}.joinToString(" < ").take(700)}"}
  finally{runCatching{stage?.close()}}
 }
 private fun Stage.game(name:String){app.go(Route.Game(app.model.titles.first{it.name==name}.key));settle(1600,12)}
 private fun Stage.play(){
  val t=app.model.titles.first{it.name==PLAYED}
  app.player.force("phase",Phase.Playing(t,t.copies.first()))
  app.player.session.begin(ControllerChoice(OnScreen.ON,app.virtuals.all().last()));app.player.session.foreground()
  app.player.force("display",StreamSetup.SessionDisplay(org.json.JSONObject()).also{it.facts=StreamFacts("HEVC",1920,1080,60,true,42_000)})
  app.go(Route.Playing);settle(1600,12)
  // The host's picture, which no picture of the app's own windows holds: the game's painted scene stands in for it.
  val screen=windows().firstNotNullOf(::surface);screen.background=BitmapDrawable(screen.resources,Invented.named(PLAYED)!!.art("back",screen.width,screen.height))
 }
 private fun surface(v:View):SurfaceView? =v as? SurfaceView?:(v as? ViewGroup)?.let{g->(0 until g.childCount).firstNotNullOfOrNull{surface(g.getChildAt(it))}}
 @Test fun draw(){
  val world=World(Made.store().hosts,group=GROUP)
  if(wide){
   shot("1-library",world)
   shot("2-game",world){game("Need for Tweed")}
   shot("3-play",world){play()}
  }else{
   shot("1-library",world)
   shot("2-game",world){game("Hollow Night Shift")}
   shot("3-game-two",world){game("Toast of Tsushima")}
   shot("4-connect",World(emptyList(),nearby="""{"rows":[{"type":"group","group_id":"g2","group_name":"Home","devices":2}]}""",group=ALONE)){app.go(Route.FirstOpen);settle(1600,10)}
   shot("5-settings",world){app.nav.settingsCat="picture";app.nav.settingsOpen=true;app.go(Route.Settings);settle(1600,12)}
  }
  assertEquals(emptyList<String>(),failed)
 }
 private companion object{
  const val PLAYED="Need for Tweed"
  const val ME=""""me":{"id":"me","name":"Phone","kind":"phone"},"version":1"""
  const val ALONE="{$ME}"
  const val GROUP="""{$ME,"group":{"id":"g","name":"Home","members":[{"id":"me","name":"Phone","kind":"phone","online":true,"this":true},{"id":"den","name":"Living room","kind":"computer","online":true},{"id":"tv","name":"Bedroom TV","kind":"tv","online":true}]}}"""
 }
}
class StoreShotsPhone:StoreShots("store-phone","w360dp-h640dp-port-xxhdpi",false)
class StoreShotsPhoneWide:StoreShots("store-phone-wide","w640dp-h360dp-land-xxhdpi",true)
class StoreShotsTablet7:StoreShots("store-tablet-7","w630dp-h1120dp-port-xhdpi",false)
class StoreShotsTablet7Wide:StoreShots("store-tablet-7-wide","w1120dp-h630dp-land-xhdpi",true)
class StoreShotsTablet10:StoreShots("store-tablet-10","w720dp-h1280dp-port-xhdpi",false)
class StoreShotsTablet10Wide:StoreShots("store-tablet-10-wide","w1280dp-h720dp-land-xhdpi",true)
