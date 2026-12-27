package app.mygs.phone

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import app.mygs.core.art.ArtKind
import app.mygs.core.library.Game
import app.mygs.ui.FadingBackdrop
import app.mygs.ui.HOME_GROUND
import app.mygs.ui.MygsColors
import app.mygs.ui.rememberArtFrame
import app.mygs.ui.rememberHomeGradient
import kotlinx.coroutines.delay

/**
 * The game behind the launcher for [top]: a game page's own (the copy that plays first; a Variants pick keeps the
 * title's art), else the Library's chosen one ([PhoneApp.backdrop]).
 */
fun backdropOf(app:PhoneApp,top:Route):Game? =
 (top as? Route.Game)?.let{r->app.model.titles.firstOrNull{it.key==r.key}?.best(app.model.playFirst,app.model::online)}?:app.backdrop

/** Backgrounds are decoded at the host's backdrop width: a phone screen is wider, so a screen-wide decode only upscales that copy at four times the memory. */
const val BACKDROP_PX=1280

/**
 * The background of [backdropOf]'s game under a scrim, decoded [BACKDROP_PX] wide, on the pages that show a game: the Library and a
 * game's own. In the Library the last loaded picture stays until the next one has loaded, so a change cross-fades between pictures.
 * A game's own page never shows another game's: it starts with its own cover, blurred, and its background comes over that; upright
 * the cover fills the width. The other pages, and a game without a picture, have the launcher's calm colour fields.
 */
@Composable
internal fun Backdrop(app:PhoneApp,top:Route){
 val upright=LocalUpright.current
 val page=top is Route.Game;val art=page||top==Route.Library;val whole=page&&upright
 val game=backdropOf(app,top)
 Fields()
 // Settle first: moving fast past covers never decodes their backgrounds. A game that was opened is not passed by.
 LaunchedEffect(game,page){if(!page)delay(Motion.PEER.toLong());app.backdropShown=game}
 val shown=if(page)game else app.backdropShown
 val id=shown?.let{"${it.hostId}/${it.id}"}
 // A late "no background" for a game no longer shown must not clear the newer one's picture.
 val now by rememberUpdatedState(shown);val g=shown
 val own=rememberArtFrame(app.art,shown,ArtKind.BACKGROUND,BACKDROP_PX,app.post){if(now==g)app.backdropImage=null}
 val cover=rememberPageCover(app,game.takeIf{page})
 val picture=if(!page)app.backdropImage else {
  val waits=own.image==null&&own.pending&&app.backdropId!=id
  val standIn=remember(waits,cover.image.takeIf{waits}){if(waits)cover.image?.let{blurred(it)} else null}
  pagePicture(own.image,app.backdropImage,app.backdropId==id,own.pending){standIn}
 }
 LaunchedEffect(own.image,picture,id,page){if(page)app.backdropImage=picture else if(own.image!=null)app.backdropImage=own.image else return@LaunchedEffect;app.backdropId=id}
 // Dark at the top for the bar, at the bottom for the covers, and at the left for the words.
 val ground=MygsColors.Background
 val side=remember{Brush.horizontalGradient(0f to MygsColors.Background.copy(alpha=SCRIM_SIDE),SIDE_END to Color.Transparent)}
 val shows=animateFloatAsState(if(art&&picture!=null)1f else 0f,Motion.drill(),label="art")
 val fills=whole&&cover.image==null&&!cover.waiting
 // Pictures and scrims in one draw node ([FadingBackdrop]): a change cross-fades with no offscreen layer. Another game's page starts anew: nothing of the last one fades out in it.
 Box(Modifier.graphicsLayer{alpha=shows.value;compositingStrategy=CompositingStrategy.ModulateAlpha}){key(id.takeIf{page}){FadingBackdrop(picture,if(fills)1f else BACKDROP_ALPHA,Motion.drill(),MygsColors.Background){
  if(fills)drawRect(Brush.verticalGradient(0f to ground.copy(alpha=0.25f),0.2f to Color.Transparent,0.4f to Color.Transparent,0.68f to ground.copy(alpha=0.75f),1f to ground.copy(alpha=0.95f)))
  else {drawRect(Brush.verticalGradient(listOf(MygsColors.Background.copy(alpha=SCRIM_TOP),MygsColors.Background.copy(alpha=SCRIM_MID),MygsColors.Background.copy(alpha=SCRIM_BOTTOM))));if(!upright)drawRect(side)}
 }}}
 PageCoverLayer(cover.image.takeIf{whole},whole){app.pageWords}
}
/** The cover of a game's page upright; it fades away with the page. */
@Composable
private fun PageCoverLayer(cover:ImageBitmap?,whole:Boolean,words:()->Float){
 var last by remember{mutableStateOf<ImageBitmap?>(null)}
 // Leaving, the page's cover stays for its way out; a page still waiting for its own has none.
 val drawn=cover?:last.takeIf{!whole}
 LaunchedEffect(drawn){last=drawn}
 val round=rememberCoverRound(drawn)
 val shows=animateFloatAsState(if(cover!=null)1f else 0f,Motion.drill(),label="cover")
 val ground=MygsColors.Background
 val top=WindowInsets.safeDrawing.getTop(LocalDensity.current).toFloat()
 if(drawn!=null&&round!=null)Canvas(Modifier.fillMaxSize().graphicsLayer{alpha=shows.value}){
  drawRect(ground)
  drawPageCover(drawn,round,top)
  // Dark under the clock, and from the page's first words down.
  drawRect(Brush.verticalGradient(listOf(ground.copy(alpha=0.3f),Color.Transparent),endY=110.dp.toPx()))
  val h=size.height;val words=(words().takeIf{it>0f}?:(h-215.dp.toPx())).coerceIn(0f,h-1f);val start=words-120.dp.toPx()
  drawRect(Brush.verticalGradient(0f to Color.Transparent,(words-start)/(h-start) to ground.copy(alpha=0.72f),1f to ground.copy(alpha=0.95f),startY=start,endY=h))
 }
}
/** The launcher's calm colour fields over their ground. */
@Composable
internal fun Fields(){
 val fields=rememberHomeGradient()
 Canvas(Modifier.fillMaxSize()){
  drawRect(Color(HOME_GROUND))
  fields?.let{drawImage(it,dstSize=IntSize(size.width.toInt(),size.height.toInt()),alpha=FIELDS_ALPHA)}
 }
}
/** The colour fields' strength over their ground: the launcher's behind its own rows. */
private const val FIELDS_ALPHA=0.6f
/** The background's strength; its scrims' top and bottom, at the left edge and where that one ends (a fraction of the width). */
private const val BACKDROP_ALPHA=0.7f
private const val SCRIM_TOP=0.6f
private const val SCRIM_MID=0.35f
private const val SCRIM_BOTTOM=0.9f
private const val SCRIM_SIDE=0.85f
private const val SIDE_END=0.6f
