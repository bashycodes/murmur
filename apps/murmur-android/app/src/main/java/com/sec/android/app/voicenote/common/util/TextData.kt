package com.sec.android.app.voicenote.common.util

import java.io.Serializable

/**
 * One word of a call transcript as Samsung Voice Recorder reads it (D197). Java serialization
 * writes the class name, the field names and [serialVersionUID] into the recording, so none of
 * them may change; minification would need a keep rule (no build type minifies).
 */
@Suppress("PropertyName")
class TextData : Serializable {
    @JvmField var ConfidenceScore = 0.0
    @JvmField var dataType = 0
    @JvmField var duration = 0L
    @JvmField var elapsedTime = 0L
    @JvmField var mText = arrayOfNulls<String>(10)
    @JvmField var speakerId = 0
    @JvmField var timeStamp = 0L

    private companion object {
        const val serialVersionUID = -7074386552926531709L
    }
}
