package com.anora.music

import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray

/** Puts neighbouring lines together, as many as Google takes at once. */
fun batches(lines: List<String>, most: Int = 3500): List<List<String>> {
    val out = mutableListOf<MutableList<String>>()
    var size = 0
    for (line in lines) {
        if (out.isEmpty() || size + line.length + 1 > most) { out += mutableListOf<String>(); size = 0 }
        out.last() += line
        size += line.length + 1
    }
    return out
}

/** The lines with words in them: Google drops an empty one at the end, and then the count is off. */
private fun sung(lines: List<String>) = lines.map { it.replace('\n', ' ').trim() }.filter { it.isNotEmpty() }

/** What [sung] left out goes back in, empty. */
fun besideTheirLines(lines: List<String>, new: List<String>): List<String> {
    val next = new.iterator()
    return lines.map { if (it.isBlank()) "" else next.next() }
}

/** The lines in the listener's language, through Google Translate. A line that is the same in both stays empty. */
suspend fun translate(lines: List<String>, language: String): List<String> = withContext(Dispatchers.IO) {
    val new = batches(sung(lines)).flatMap { batch ->
        val answer = ask(batch.joinToString("\n"), language)
        val parts = answer.getJSONArray(0)
        val text = (0 until parts.length()).joinToString("") { parts.getJSONArray(it).let { if (it.isNull(0)) "" else it.getString(0) } }.split('\n')
        // Lines that ran together can't be put next to the right ones.
        if (text.size != batch.size) batch.map { "" } else text.mapIndexed { i, line -> line.trim().takeIf { !it.equals(batch[i], true) } ?: "" }
    }
    besideTheirLines(lines, new)
}

private fun ask(text: String, language: String): JSONArray {
    val connection = URL("https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=${URLEncoder.encode(language, "UTF-8")}&dt=t").openConnection() as HttpURLConnection
    try {
        connection.connectTimeout = 10_000
        connection.readTimeout = 15_000
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("User-Agent", "Mozilla/5.0")
        connection.setRequestProperty("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8")
        connection.outputStream.use { it.write("q=${URLEncoder.encode(text, "UTF-8")}".toByteArray()) }
        if (connection.responseCode != 200) error("Google Translate answered ${connection.responseCode}")
        return JSONArray(connection.inputStream.use { it.readBytes().decodeToString() })
    } finally {
        connection.disconnect()
    }
}

/** Google's name for the chosen language. */
fun translateTo(): String = Settings.translate.let { if (it == "phone") Locale.getDefault().toLanguageTag() else it }
    .let { if (it.startsWith("zh")) (if (it.contains("TW") || it.contains("HK") || it.contains("Hant")) "zh-TW" else "zh-CN") else it.substringBefore('-') }
