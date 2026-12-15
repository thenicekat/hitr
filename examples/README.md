# Try Hitr with public APIs

## Run the approval demo

Use an Apple Silicon Mac with Node.js 22. From the repository root, run the demo with [Hitr 0.4.0 or later](https://github.com/thenicekat/hitr/releases/latest) installed in Applications.

```sh
node examples/demo.mjs /Applications/hitr.app/Contents/MacOS/hitr
```

To build from source instead, install the [build tools](../docs/DEVELOPMENT.md) and run these commands.

```sh
cargo tauri build --debug --no-bundle
node examples/demo.mjs
```

The script starts Hitr with a temporary profile and a copy of the Playground collection. Your normal notebook, credentials and grants stay separate. Keep the demo window open and use only the sample data.

1. Click the new floating icon, then **Open APIs** or **APIs**. Choose **Unlock credentials** and create a disposable password.
2. Open **Agent Access & Environments**, enable MCP, and choose **Set access** beside **Playground**. Select **Approval required**, keep **In 5 minutes**, then choose **Grant access**.
3. Press Enter in the terminal. The script acts as an MCP client. Click the floating badge and choose **Allow once** for the GET to read a sample post.
4. In the floating panel or **Agent Access & Environments → Activity**, review the POST and choose **Deny** to stop it or **Allow once** to send it. The terminal prints the outcome.
5. Quit the demo app with ⌘Q. The script removes its temporary profile on normal exit.

The demo sends real HTTPS traffic to [JSONPlaceholder](https://jsonplaceholder.typicode.com/), which simulates writes. It needs no API token or AI account. A successful run normally returns 200 for the read and 201 for the approved write. If the build is elsewhere, pass its executable path as the first script argument.

## Try an existing MCP client

Open **one** collection folder from the API sidebar, then follow [agent setup](../docs/AGENT_ACCESS.md). The sample requests explicitly disable authentication. Each environment points to a public service. Keep private data out of these requests.

| Collection | Environment | Prompt |
| --- | --- | --- |
| [playground](playground) | Playground | Use Hitr to read a post, then call Create a post with its saved body. Stop if denied. |
| [github](github) | Public GitHub | Use Hitr to find the latest Hitr release and tell me the tag. |
| [httpbin](httpbin) | Echo | Use Hitr to send Echo a message and show the returned JSON field. |

The floating approval panel requires Hitr 0.4.0 or later. Older releases can send the POST immediately. Check the version before trying the demo.
