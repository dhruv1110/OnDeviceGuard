package io.github.dhruv1110.ondeviceguard

import android.content.ContentProvider
import android.content.ContentValues
import android.content.pm.ApplicationInfo
import android.database.Cursor
import android.net.Uri
import android.util.Log

/** Configure host mode without loading Rust, printing, storing data, or accessing a URL. */
class DeveloperNoticeProvider : ContentProvider() {
    override fun onCreate(): Boolean {
        val app = context?.applicationContext ?: return true
        OnDeviceGuardDeveloperNotice.configure(
            app.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0,
        ) { notice -> Log.i("OnDeviceGuard", notice) }
        return true
    }

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?,
                       selectionArgs: Array<out String>?, sortOrder: String?): Cursor? = null
    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?,
                        selectionArgs: Array<out String>?): Int = 0
}
