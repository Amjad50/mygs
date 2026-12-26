package app.mygs.ui

import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The type roles and corners both apps share; each app's own tokens add its sizes. */
abstract class MygsType {
 /** Panels, sheets, windows, menus, cards and notifications. What shows art takes [ArtShape] instead. */
 val CardRadius=10.dp
 /** Buttons, rows, fields, tabs and tools. */
 val ControlRadius=8.dp
 // Type roles: 28 page title, 20 selected item, 16 screen title, 14 row, 12 caption, 11 hint.
 val PageTitle=TextStyle(fontSize=28.sp,fontWeight=FontWeight.Bold,color=MygsColors.Foreground)
 val ItemTitle=TextStyle(fontSize=20.sp,fontWeight=FontWeight.SemiBold,color=MygsColors.Foreground)
 val ScreenTitle=TextStyle(fontSize=16.sp,fontWeight=FontWeight.SemiBold,color=MygsColors.Foreground)
 val Row=TextStyle(fontSize=14.sp,color=MygsColors.Foreground)
 val Caption=TextStyle(fontSize=12.sp,color=MygsColors.Muted)
 val Hint=TextStyle(fontSize=11.sp,color=MygsColors.Muted)
}
