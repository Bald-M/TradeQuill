// Disposable Windows desktop test driver. Receives requests over the child process's private stdin.
use std::sync::mpsc::Sender;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR,
    Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
};

pub fn dispatch(
    controller: ICoreWebView2Controller,
    method: String,
    params: String,
    tx: Sender<Result<String, String>>,
) {
    if !matches!(
        method.as_str(),
        "Runtime.evaluate"
            | "Page.captureScreenshot"
            | "Input.dispatchKeyEvent"
            | "Input.dispatchMouseEvent"
    ) {
        let _ = tx.send(Err("Unknown QA operation".to_string()));
        return;
    }
    let callback_tx = tx.clone();
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |status, output| {
            let _ = callback_tx.send(status.map(|_| output).map_err(|e| e.to_string()));
            Ok(())
        }));
    let method = CoTaskMemPWSTR::from(method.as_str());
    let params = CoTaskMemPWSTR::from(params.as_str());
    // The application dispatches this function on its own WebView2 UI thread.
    let result = unsafe {
        controller.CoreWebView2().and_then(|webview| {
            webview.CallDevToolsProtocolMethod(
                *method.as_ref().as_pcwstr(),
                *params.as_ref().as_pcwstr(),
                &handler,
            )
        })
    };
    if let Err(e) = result {
        let _ = tx.send(Err(e.to_string()));
    }
}
