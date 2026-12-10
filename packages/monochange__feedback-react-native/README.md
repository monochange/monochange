# @monochange/feedback-react-native

<!-- {=feedbackReactNativePackage} -->

Install `@monochange/feedback-react-native` with React 18+ and React Native 0.76+. It exports `FeedbackSheet` and `FeedbackClient`, providing native controls for conversations, suggestions, votes, submissions, replies, and delivery status with no WebView required.

Read the [React Native integration guide](https://monochange.dev/book/guide/feedback-widget#react-native).

`FeedbackSheet` requires a stable `client`, `visible`, `identityKey`, and `onClose`. Optional properties are `onSubmitted`, `theme`, and `labels`. Changing `identityKey` clears the prior account's draft and credentials. The component refreshes delivery status while visible and after resuming; the host owns the client's final `destroy()` call.

Use backend-issued **mobile** sessions. Never ship a backend credential or model key in the app bundle. See the [example `App.tsx`](https://github.com/monochange/monochange/blob/main/packages/monochange__feedback-react-native/examples/App.tsx) for host authentication, a custom launcher, and iOS/Android configuration.

<!-- {/feedbackReactNativePackage} -->
