package org.balaur.platform;

import android.app.Activity;
import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Network;

import org.json.JSONException;
import org.json.JSONObject;

/**
 * Whether the device has a network: {@code network_changed} on Android.
 * The connectivity service's default-network callback says a network as it
 * is registered, if there is one, and again at every change; with none at
 * all it says nothing, so that is said here.
 *
 * {@code balaur_platform} calls {@link #listen} from the game's thread and
 * registers {@link #answer}, which takes an arrival from any thread.
 */
public final class Connectivity {
    private static final String NETWORK = "network";
    private static final String KEY_ONLINE = "online";
    /** What arrives unasked carries the request no call is given. */
    private static final long ARRIVAL = 0;

    /** Whether the callback is registered. UI thread alone. */
    private static boolean listening;

    private Connectivity() {}

    /** Under request 0, an arrival as JSON. Registered by balaur_platform. */
    static native void answer(long request, String json);

    /** Register the callback, once for the process. */
    public static void listen(final Activity game) {
        game.runOnUiThread(() -> {
            if (listening) {
                return;
            }
            listening = true;
            ConnectivityManager manager =
                (ConnectivityManager) game.getSystemService(Context.CONNECTIVITY_SERVICE);
            if (manager == null) {
                return;
            }
            manager.registerDefaultNetworkCallback(new ConnectivityManager.NetworkCallback() {
                @Override
                public void onAvailable(Network network) {
                    say(true);
                }

                @Override
                public void onLost(Network network) {
                    say(false);
                }
            });
            if (manager.getActiveNetwork() == null) {
                say(false);
            }
        });
    }

    private static void say(boolean online) {
        JSONObject arrival = Device.kind(NETWORK);
        try {
            arrival.put(KEY_ONLINE, online);
        } catch (JSONException e) {
            // A string key and a boolean never fail.
        }
        answer(ARRIVAL, arrival.toString());
    }
}
