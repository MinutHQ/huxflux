# phones

The program `huxflux-push`. It passes notifications from hubs on to phones, because Apple and Google accept messages only from the app's publisher. Whoever publishes an app hosts it. It can't read the messages.

| Request | From | What happens |
|---|---|---|
| `GET /health` | The host | Says that it runs |
| `POST /v1/phones` | The app | Gives an address for one hub. The same phone, app and hub always get the same one |
| `POST /v1/push/{address}` | That hub | Sends a message, as [RFC 8030](https://www.rfc-editor.org/rfc/rfc8030) describes Web Push |
| `DELETE /v1/push/{address}` | The app | Ends the address |

For a hub it is a push service like that of a browser. It runs apart from the [relay](../relay/README.md), and neither knows about the other.

## What a hub gets back

| Answer | Meaning |
|---|---|
| 201 | Apple or Google has accepted it. Whether the phone shows it, nobody learns |
| 200 with `push-skipped` | Not sent, because the phone has had three silent messages within an hour. Nothing has to be done. The hub notes it in its log |
| 404, 410 | The phone is gone, with the reason of Apple or Google. The address is deleted |
| 429 with `Retry-After` | Later: too many messages, a problem at Apple or Google, or one with the publisher's key |
| 403 | Not signed by the hub that the phone named |
| 400, 413 | Not an encrypted message, or more than 2,918 bytes |

- **It never repeats a message by itself, and keeps none.** The hub does that, eight times at most. The hub gives each message a mark that stays the same, so one that was sent already isn't sent again within an hour. This memory ends with a restart. On an iPhone a second one then replaces the first.
- **Two differences from the standard:** messages must be smaller than its 4,096 bytes, because Apple allows no more once they are text. And there is no `Location` in the answer, because nothing is kept.

## What phones get

| | iPhone | Android |
|---|---|---|
| To show | "Something needs you" with the encrypted text, which the app replaces before it is seen | Only the encrypted text. The app shows it |
| Urgency | At once, or when it suits the phone | The same |
| Phone is off | Apple keeps **only one message for each app**, usually the last, for a day | Google keeps them for a day |
| A newer message about the same thing | Replaces the older one | The app does that |
| Taking back | Silent, at most three an hour, not kept | Silent |

**Taking back isn't reliable on an iPhone.** [Apple says](https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app) that silent messages have low priority, may be held back and aren't guaranteed, and advises at most two or three an hour. If the user has closed the app by force, they never arrive. So the app also has to clean up whenever it runs. This program leaves out what goes beyond three an hour, and tells the hub. Apple doesn't keep them for a phone that is off, because they could push out a message that the user has to see.

## Limits

| What | At once | Then |
|---|---|---|
| Each address | 60 | One every 30 seconds |
| Each hub | 200 | One every 2 seconds |
| To phones that never got anything | 100 | 10 each second |
| New phones | 100 | 10 each second |
| Everything | 1,000 | 200 each second, or `--max-per-second` |

Unsigned requests are refused before they count. Limits for each network address belong in the load balancer, for `/v1/phones` above all.

## What it saves

One SQLite file with a row for each phone and hub: the hash of the address, the app, the phone's token, the hub's public key, when the app registered, and the day of the last use. The token is encrypted with a secret that isn't in the file. No text, no time of a message, and nothing about who got what in the log. A phone is forgotten after 90 days without use, or after 7 if it never got anything.

## Host it

One process behind something that provides HTTPS. A second one would forget what the first has sent.

1. **Apple:** in your developer account, under Keys, create one for the Apple Push Notifications service. Best is one for production and your app only. Download the `.p8` file, which works once, and note the key ID and your team ID. Builds for development need a second key for the sandbox.
2. **Google:** make a Firebase project and add your Android app with its package name. In Google Cloud, create a service account with the role "Firebase Cloud Messaging API Admin" and download its key as JSON.
3. **List your apps** in a file, with the keys next to it:

   ```json
   [
     { "platform": "apple", "app": "com.example.app", "key_file": "AuthKey.p8", "key_id": "ABC123DEFG", "team_id": "DEF123GHIJ" },
     { "platform": "apple", "app": "com.example.app", "sandbox": true, "key_file": "Sandbox.p8", "key_id": "HIJ123KLMN", "team_id": "DEF123GHIJ" },
     { "platform": "google", "app": "com.example.app", "key_file": "service-account.json" }
   ]
   ```

4. **Make a secret** with `openssl rand -base64 32`, and keep it where your host keeps secrets, not next to the database.
5. **Start it** and set its address in your app.

| Variable | Meaning | Default |
|---|---|---|
| `HUXFLUX_PUSH_SECRET` | The secret. Only as a variable | |
| `HUXFLUX_PUSH_URL` | Where hubs reach it, with `https`. Hubs sign for this address | |
| `HUXFLUX_PUSH_APPS` | The file with your apps | |
| `HUXFLUX_PUSH_FILE` | The database, on a disk that stays | `push.db` |
| `HUXFLUX_PUSH_LISTEN` | Where it listens, without HTTPS | `0.0.0.0:8080` |
| `HUXFLUX_PUSH_MAX_PHONES` | Phones it remembers | 1,000,000 |
| `HUXFLUX_PUSH_MAX_PER_SECOND` | Messages each second | 200 |

**If the secret or the database leaks,** start with a new secret and without the file. Hubs then drop the old addresses, and apps get new ones when they are opened. If a key of Apple or Google leaks, revoke it there and put the new one in the list.

## What the phone app has to do

1. **At each start,** ask the system for its token. Apple's as hexadecimal digits.
2. **For each paired hub,** make a P-256 key pair and 16 random bytes, and keep them in the key store. On iOS, in a keychain group that the extension can read too, and readable after the first unlock.
3. **Register** with `POST /v1/phones`: `platform` (`apple` or `google`), `app`, `token`, `sandbox` for a development build, and as `hub_key` the `public_key` of `web_push` from the hub's `GET /v1/notifications`. **Never send the 16 bytes here,** because whoever has them can make up messages.
4. **Give the hub** the `endpoint` with the public key and the 16 bytes, as a browser's push subscription. Do 3 and 4 at each start. Nothing changes if nothing is new.
5. **Decrypt** what is in `huxflux` (Base64 without padding, for addresses) as [RFC 8291](https://www.rfc-editor.org/rfc/rfc8291) says. After the text comes a 2 and then zeros. Then follow [what an app must do](../notifications/README.md#what-an-app-must-do).
6. **If it can't be decrypted,** show "Something needs you" from the app itself and never a text from the message.
7. **At each start and when a notification is opened,** ask the hub for "Needs you" and remove the notifications about everything else. Also remove those about chats that were read on another device: `reading.has_news` of their agent is false.
8. **When the user removes a hub,** call `DELETE` on the address.

**iOS** also needs the push capability, the background mode for remote notifications, and a notification service extension. The extension decrypts and puts in the title and text, within 30 seconds. It sets the message's `id` as `threadIdentifier` and in `userInfo`, so that the app finds it for taking back. Silent messages arrive in the app itself, not in the extension.

**Android** gets data messages, also in the background. The app shows each as a notification with the message's `id` as its tag. It must show something for each urgent one, or Google lowers their priority.

## Later

Everyone who has a phone's token can register it, so made-up tokens cost Apple and Google requests until they are found out. **App Attest** from Apple and **Play Integrity** from Google could prove that the publisher's own app asks. Both need a check at registration and tie people to the official stores, so it would be a setting.

## Tests

`tests/` uses the hub's real sending and encryption against an Apple and a Google on this computer, which count and can fail. The real ones are never contacted. So HTTPS to them and their keys are untested until somebody hosts it.
