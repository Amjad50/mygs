package app.mygs.ui

import java.io.File
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class GradientCacheTest{
 @get:Rule val temp=TemporaryFolder()
 private val colors=intArrayOf(HOME_GROUND,0xff334455.toInt(),0xff123456.toInt(),HOME_GROUND)

 @Test fun roundTripAndReplace(){
  val file=File(temp.root,"gradient")
  writeGradient(file,7,2,2,colors)
  assertArrayEquals(colors,readGradient(file,7,2,2))
  val replacement=colors.reversedArray()
  writeGradient(file,7,2,2,replacement)
  assertArrayEquals(replacement,readGradient(file,7,2,2))
  assertEquals(listOf(file.name),temp.root.list()!!.toList())
 }

 /** A file an earlier version wrote, one big-endian number at a time, still reads. */
 @Test fun readsTheFormatOnDisk(){
  val file=File(temp.root,"gradient")
  java.io.DataOutputStream(java.util.zip.GZIPOutputStream(file.outputStream())).use{out->listOf(7,2,2).forEach(out::writeInt);colors.forEach(out::writeInt)}
  assertArrayEquals(colors,readGradient(file,7,2,2))
 }

 @Test fun rejectsOtherVersionsAndSizes(){
  val file=File(temp.root,"gradient")
  writeGradient(file,7,2,2,colors)
  assertNull(readGradient(file,8,2,2))
  assertNull(readGradient(file,7,4,1))
 }

 @Test fun ignoresBadOrTruncatedData(){
  val file=File(temp.root,"gradient")
  file.writeText("broken")
  assertNull(readGradient(file,7,2,2))
  writeGradient(file,7,2,2,colors)
  file.writeBytes(file.readBytes().dropLast(4).toByteArray())
  assertNull(readGradient(file,7,2,2))
 }
}
