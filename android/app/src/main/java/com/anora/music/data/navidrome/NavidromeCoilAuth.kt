package com.anora.music.data.navidrome

import coil3.intercept.Interceptor
import coil3.request.ImageResult

/** Signs cover loads aimed at the Navidrome server; Coil's own transport skips the app's client. */
class NavidromeCoilAuth : Interceptor {
    override suspend fun intercept(chain: Interceptor.Chain): ImageResult {
        val signed = (chain.request.data as? String)?.let(NavidromeAuth::signed) ?: return chain.proceed()
        return chain.withRequest(chain.request.newBuilder().data(signed).build()).proceed()
    }
}
