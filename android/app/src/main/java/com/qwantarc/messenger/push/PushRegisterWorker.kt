package com.qwantarc.messenger.push

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit

/**
 * Sees a registration for pushes through, with the app closed or without a
 * network at first: tries again until it's done, less and less often. Until
 * then, nothing would wake the app.
 */
class PushRegisterWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result = if (Push.tryAgain(applicationContext)) Result.success() else Result.retry()

    companion object {
        private const val NAME = "push-register"

        fun enqueue(context: Context) {
            val request = OneTimeWorkRequestBuilder<PushRegisterWorker>()
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                // An answer takes a few seconds, and then there's no need for this.
                .setInitialDelay(30, TimeUnit.SECONDS)
                .build()
            // The one that's trying already goes on, at its own pace.
            WorkManager.getInstance(context).enqueueUniqueWork(NAME, ExistingWorkPolicy.KEEP, request)
        }

        fun cancel(context: Context) {
            WorkManager.getInstance(context).cancelUniqueWork(NAME)
        }
    }
}
