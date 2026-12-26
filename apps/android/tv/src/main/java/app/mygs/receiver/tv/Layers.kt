package app.mygs.receiver.tv

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue

/**
 * One thing that can take Back: a page's own step, or something [over] the page (a menu, a panel, the search), which
 * also keeps focus and the screen's shortcuts to itself. [back] is one Back: false passes it on to the layer under this
 * one. It never plays the cue: the root has.
 */
class Layer(internal val over:Boolean,internal var back:()->Boolean={false}){
 /** True while it hides all of the screen ([coversScreen]). Set once the layer is composed, after it opened: a state, so the draw that asks sees it come. */
 internal var covers by mutableStateOf<()->Boolean>({false})
 /** A state of its own, so what draws one layer does not follow the others. */
 var open by mutableStateOf(false);internal set
}

/** What is open, in the order it opened: who takes Back, what keeps focus from the screen and what hides it. */
class Layers{
 private val list=mutableStateListOf<Layer>()
 fun set(layer:Layer,open:Boolean){
  if(layer.open==open)return
  layer.open=open;if(open)list+=layer else list-=layer
 }
 internal fun over(except:List<Layer> =emptyList())=list.any{it.over&&it !in except}
 internal fun covered()=list.any{it.covers()}
 /** What lies over the page answers first, however late the page was composed; then the page. The newest of each first. */
 internal fun back()=list.sortedBy{it.over}.asReversed().any{it.back()}
}

/** A page's step or what lies [over] it, which answers only while its page is not [hidden]: one sliding away passes Back on. */
internal fun pageLayer(over:Boolean,hidden:()->Boolean,back:()->Boolean)=Layer(over){!hidden()&&back()}

/** [back] answers Back while this is composed and [open], and its page shows ([LocalPageHidden]); false passes it on. */
@Composable
fun BackLayer(open:Boolean=true,over:Boolean=false,back:()->Boolean){
 val nav=LocalNav.current
 val hidden=LocalPageHidden.current
 val now by rememberUpdatedState(back)
 val layer=remember{pageLayer(over,hidden){now()}}
 DisposableEffect(open){nav.layers.set(layer,open);onDispose{nav.layers.set(layer,false)}}
}
