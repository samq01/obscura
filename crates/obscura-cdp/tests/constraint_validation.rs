//! Regression coverage for HTML constraint validation through the page's JS
//! surface. All forms are local fixtures; no external form is submitted.
use obscura_cdp::dispatch::{dispatch, CdpContext};
use obscura_cdp::types::CdpRequest;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

async fn cdp(ctx: &mut CdpContext, id: u64, method: &str, params: Value, session: &str) -> Value {
    let response = dispatch(&CdpRequest {
        id,
        method: method.into(),
        params,
        session_id: Some(session.into()),
    }, ctx).await;
    assert!(response.error.is_none(), "{method}: {:?}", response.error);
    let result = response.result.expect("CDP result");
    assert!(result["exceptionDetails"].is_null(), "{method}: {result}");
    result
}

async fn page(html: &'static str, session: &'static str)
    -> (CdpContext, String, JoinHandle<()>)
{
    std::env::set_var("OBSCURA_ALLOW_PRIVATE_NETWORK", "1");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        loop {
            let mut chunk = [0u8; 4096];
            let count = socket.read(&mut chunk).await.unwrap();
            assert_ne!(count, 0, "request ended before headers");
            request.extend_from_slice(&chunk[..count]);
            if request.windows(4).any(|part| part == b"\r\n\r\n") { break; }
            assert!(request.len() < 1024 * 1024, "request headers too large");
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(), html
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    let mut ctx = CdpContext::new();
    let page_id = ctx.create_page();
    ctx.sessions.insert(session.into(), page_id.clone());
    cdp(&mut ctx, 1, "Page.navigate",
        json!({"url":format!("http://{address}/fixture"),"waitUntil":"load"}), session).await;
    (ctx, page_id, server)
}

fn json_value(result: &Value) -> Value {
    serde_json::from_str(result["result"]["value"].as_str().expect("JSON string from page"))
        .expect("valid JSON from page")
}

#[tokio::test(flavor = "current_thread")]
async fn control_validity_is_live_and_dispatches_invalid_events() {
    let html = r#"<!doctype html><form id="f">
      <input id="required" required>
      <input id="email" type="email">
      <input id="pattern" pattern="[A-Z]{3}">
      <input id="number" type="number" min="2" max="8" step="2">
      <input id="disabled" required disabled>
      <fieldset disabled><legend><input id="legendControl" required></legend><input id="fieldsetControl" required></fieldset>
      <datalist id="choices"><input id="datalistControl" required></datalist>
      <input id="readonly" required readonly>
      <input id="hidden" type="hidden" required>
      <input id="check" type="checkbox" required>
      <input id="radioRequired" type="radio" name="choices" required>
      <input id="radioPeer" type="radio" name="choices">
      <input id="radioOptional" type="radio" name="optional">
      <textarea id="message" required></textarea>
      <select id="choice" required><option value="" disabled>Choose</option><option value="yes">Yes</option></select>
    </form>"#;
    let (mut ctx, _page_id, server) = page(html, "validation-1").await;
    server.await.unwrap();
    let result = cdp(&mut ctx, 2, "Runtime.evaluate", json!({
        "expression": r#"(() => {
          const get = id => document.getElementById(id);
          const required = get('required');
          let invalidEvents = [];
          required.addEventListener('invalid', event =>
            invalidEvents.push({bubbles:event.bubbles, cancelable:event.cancelable}));
          const initial = {
            required: required.required,
            willValidate: required.willValidate,
            valueMissing: required.validity.valueMissing,
            valid: required.validity.valid,
            check: required.checkValidity(),
            invalidEvents: invalidEvents.length,
            eventBubbles: invalidEvents[0] && invalidEvents[0].bubbles,
            eventCancelable: invalidEvents[0] && invalidEvents[0].cancelable
          };
          const retainedValidity = required.validity;
          required.value = 'present';
          const afterValue = {
            valueMissing: required.validity.valueMissing,
            retainedReferenceLive: retainedValidity.valueMissing === false,
            valid: required.validity.valid,
            check: required.checkValidity()
          };
          const email = get('email'); email.value = 'not-an-email';
          const malformedEmail = get('email').cloneNode();
          malformedEmail.value = 'a..b@example.test';
          const pattern = get('pattern'); pattern.value = 'abc';
          const patternSuffixNewline = document.createElement('input');
          patternSuffixNewline.pattern = '[A-Z]{3}';
          patternSuffixNewline.value = 'ABC\n';
          const patternPropertyReflectsAttribute =
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'pattern')?.get instanceof Function &&
            patternSuffixNewline.getAttribute('pattern') === '[A-Z]{3}';
          const fakeControl = {
            nodeType: 1, localName: 'input',
            namespaceURI: 'http://www.w3.org/1999/xhtml', _nid: -1
          };
          let fakeBrandRejected = false;
          try {
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'checkValidity')
              .value.call(fakeControl);
          } catch (error) {
            fakeBrandRejected = error instanceof TypeError;
          }
          let fakeGetterRejected = false;
          try {
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'validity')
              .get.call(fakeControl);
          } catch (error) {
            fakeGetterRejected = error instanceof TypeError;
          }
          const number = get('number'); number.value = '3';
          const badNumber = document.createElement('input');
          badNumber.type = 'number';
          badNumber.value = 'not-a-number';
          const disabled = get('disabled');
          const legendControl = get('legendControl');
          const fieldsetControl = get('fieldsetControl');
          const datalistControl = get('datalistControl');
          const readonly = get('readonly');
          const hidden = get('hidden');
          const checkbox = get('check');
          const radioRequired = get('radioRequired');
          const radioPeer = get('radioPeer');
          const radioOptional = get('radioOptional');
          const looseRadio = document.createElement('input');
          looseRadio.type = 'RADIO';
          looseRadio.name = 'loose-group';
          looseRadio.required = true;
          const looseRadioPeer = document.createElement('input');
          looseRadioPeer.type = 'radio';
          looseRadioPeer.name = 'loose-group';
          document.body.append(looseRadio, looseRadioPeer);
          const textarea = get('message');
          const select = get('choice');
          required.setCustomValidity('Custom message');
          const custom = {
            flag: required.validity.customError,
            valid: required.validity.valid,
            message: required.validationMessage
          };
          required.setCustomValidity('');
          return JSON.stringify({
            initial, afterValue,
            emailMismatch: email.validity.typeMismatch,
            malformedEmailMismatch: malformedEmail.validity.typeMismatch,
            fakeBrandRejected, fakeGetterRejected,
            patternMismatch: pattern.validity.patternMismatch,
            patternSuffixNewlineMismatch: patternSuffixNewline.validity.patternMismatch,
            patternPropertyReflectsAttribute,
            stepMismatch: number.validity.stepMismatch,
            badInput: badNumber.validity.badInput,
            disabled: [disabled.willValidate, disabled.checkValidity()],
            fieldsetLegendExemption: [legendControl.willValidate, fieldsetControl.willValidate, fieldsetControl.checkValidity()],
            datalistBarred: [datalistControl.willValidate, datalistControl.checkValidity()],
            readonly: [readonly.willValidate, readonly.checkValidity()],
            hidden: [hidden.willValidate, hidden.checkValidity()],
            checkboxMissing: checkbox.validity.valueMissing,
            radioRequiredMissing: radioRequired.validity.valueMissing,
            radioPeerMissing: radioPeer.validity.valueMissing,
            radioOptionalMissing: radioOptional.validity.valueMissing,
            looseRadioMissing: looseRadio.validity.valueMissing,
            looseRadioPeerMissing: looseRadioPeer.validity.valueMissing,
            textareaMissing: textarea.validity.valueMissing,
            selectMissing: select.validity.valueMissing,
            custom, customCleared: [required.validity.customError, required.validity.valid],
            requiredDoesNotReflectOnDiv: !('required' in document.createElement('div')),
            divHasNoConstraintValidation: !('validity' in document.createElement('div')) &&
              !('checkValidity' in document.createElement('div')) &&
              !('setCustomValidity' in document.createElement('div')),
            barredInterfaces: (() => {
              const button = document.createElement('button');
              const fieldset = document.createElement('fieldset');
              const output = document.createElement('output');
              return [button, fieldset, output].map(el => [el.willValidate, el.validity.valid, el.checkValidity()]);
            })()
          });
        })()"#,
        "returnByValue": true
    }), "validation-1").await;
    let value = json_value(&result);
    assert_eq!(value["initial"]["required"], true);
    assert_eq!(value["initial"]["willValidate"], true);
    assert_eq!(value["initial"]["valueMissing"], true);
    assert_eq!(value["initial"]["valid"], false);
    assert_eq!(value["initial"]["check"], false);
    assert_eq!(value["initial"]["invalidEvents"], 1);
    assert_eq!(value["initial"]["eventBubbles"], false);
    assert_eq!(value["initial"]["eventCancelable"], true);
    assert_eq!(value["afterValue"], json!({"valueMissing":false,"retainedReferenceLive":true,"valid":true,"check":true}));
    assert_eq!(value["emailMismatch"], true);
    assert_eq!(value["malformedEmailMismatch"], true);
    assert_eq!(value["fakeBrandRejected"], true);
    assert_eq!(value["fakeGetterRejected"], true);
    assert_eq!(value["patternMismatch"], true);
    assert_eq!(value["patternSuffixNewlineMismatch"], true);
    assert_eq!(value["patternPropertyReflectsAttribute"], true);
    assert_eq!(value["stepMismatch"], true);
    assert_eq!(value["badInput"], true);
    assert_eq!(value["disabled"], json!([false,true]));
    assert_eq!(value["fieldsetLegendExemption"], json!([true,false,true]));
    assert_eq!(value["datalistBarred"], json!([false,true]));
    assert_eq!(value["readonly"], json!([false,true]));
    assert_eq!(value["hidden"], json!([false,true]));
    assert_eq!(value["checkboxMissing"], true);
    assert_eq!(value["radioRequiredMissing"], true);
    assert_eq!(value["radioPeerMissing"], true);
    assert_eq!(value["radioOptionalMissing"], false);
    assert_eq!(value["looseRadioMissing"], true);
    assert_eq!(value["looseRadioPeerMissing"], true);
    assert_eq!(value["textareaMissing"], true);
    assert_eq!(value["selectMissing"], true);
    assert_eq!(value["custom"], json!({"flag":true,"valid":false,"message":"Custom message"}));
    assert_eq!(value["customCleared"], json!([false,true]));
    assert_eq!(value["requiredDoesNotReflectOnDiv"], true);
    assert_eq!(value["divHasNoConstraintValidation"], true);
    assert_eq!(value["barredInterfaces"], json!([[false,true,true],[false,true,true],[false,true,true]]));
}

#[tokio::test(flavor = "current_thread")]
async fn request_submit_validates_before_submit_and_honours_bypass_flags() {
    let html = r#"<!doctype html><form id="f">
      <input id="required" name="required" required>
      <button id="normal" type="submit">Send</button>
      <button id="skip" type="submit" formnovalidate>Skip validation</button>
      <input id="skipInput" type="submit" formnovalidate>
    </form>"#;
    let (mut ctx, _page_id, server) = page(html, "validation-2").await;
    server.await.unwrap();
    let result = cdp(&mut ctx, 2, "Runtime.evaluate", json!({
        "expression": r#"(() => {
          const form = document.getElementById('f');
          const required = document.getElementById('required');
          const skip = document.getElementById('skip');
          const skipInput = document.getElementById('skipInput');
          let invalidEvents = 0;
          let submitEvents = 0;
          required.addEventListener('invalid', () => invalidEvents++);
          form.addEventListener('submit', event => { submitEvents++; event.preventDefault(); });
          const first = form.requestSubmit();
          const afterInvalid = [submitEvents, invalidEvents, form.checkValidity()];
          required.value = 'ok';
          form.requestSubmit();
          const afterValid = [submitEvents, invalidEvents];
          required.value = '';
          form.noValidate = true;
          form.requestSubmit();
          const afterNoValidate = [submitEvents, invalidEvents, form.noValidate, form.hasAttribute('novalidate')];
          form.noValidate = false;
          form.requestSubmit(skip);
          const afterButtonNoValidate = [submitEvents, invalidEvents, skip.formNoValidate];
          form.requestSubmit(skipInput);
          let submitMethodCalls = 0;
          form._navigateSubmit = () => { submitMethodCalls++; };
          form.submit();
          const afterSubmitMethod = [submitEvents, invalidEvents, submitMethodCalls];
          return JSON.stringify({
            afterInvalid, afterValid, afterNoValidate, afterButtonNoValidate,
            afterInputNoValidate: [submitEvents, invalidEvents, skipInput.formNoValidate, skipInput.hasAttribute('formnovalidate')],
            afterSubmitMethod,
            afterFormNoValidate: [submitEvents, invalidEvents, skip.formNoValidate, skip.hasAttribute('formnovalidate')],
            formNoValidateReflection: skip.formNoValidate,
            formRequiredStillInvalid: form.checkValidity()
          });
        })()"#,
        "returnByValue": true
    }), "validation-2").await;
    let value = json_value(&result);
    assert_eq!(value["afterInvalid"], json!([0,1,false]));
    assert_eq!(value["afterValid"], json!([1,2]));
    assert_eq!(value["afterNoValidate"], json!([2,2,true,true]));
    assert_eq!(value["afterButtonNoValidate"], json!([3,2,true]));
    assert_eq!(value["afterInputNoValidate"], json!([4,2,true,true]));
    assert_eq!(value["afterSubmitMethod"], json!([4,2,1]));
    assert_eq!(value["afterFormNoValidate"], json!([4,2,true,true]));
    assert_eq!(value["formNoValidateReflection"], true);
    assert_eq!(value["formRequiredStillInvalid"], false);
}

#[tokio::test(flavor = "current_thread")]
async fn form_validation_includes_external_controls_in_tree_order() {
    let html = r#"<!doctype html>
      <input id="external" form="f" required>
      <form id="f"><input id="inside" required></form>"#;
    let (mut ctx, _page_id, server) = page(html, "validation-3").await;
    server.await.unwrap();
    let result = cdp(&mut ctx, 2, "Runtime.evaluate", json!({
        "expression": r#"(() => {
          const form = document.getElementById('f');
          const external = document.getElementById('external');
          const inside = document.getElementById('inside');
          const events = [];
          external.addEventListener('invalid', () => events.push('external'));
          inside.addEventListener('invalid', () => events.push('inside'));
          const controls = Array.from(form.elements).map(control => control.id);
          return JSON.stringify({
            valid: form.checkValidity(),
            owner: external.form === form,
            controls,
            events
          });
        })()"#,
        "returnByValue": true
    }), "validation-3").await;
    let value = json_value(&result);
    assert_eq!(value["valid"], false);
    assert_eq!(value["owner"], true);
    assert_eq!(value["controls"], json!(["external", "inside"]));
    assert_eq!(value["events"], json!(["external", "inside"]));
}

#[tokio::test(flavor = "current_thread")]
async fn length_constraints_require_user_edit_and_reset_clears_dirty_state() {
    let html = r#"<!doctype html><form id="f">
      <input id="short" minlength="4">
      <input id="long" maxlength="3" value="ab">
      <textarea id="area" minlength="4"></textarea>
    </form>"#;
    let (mut ctx, _page_id, server) = page(html, "validation-4").await;
    server.await.unwrap();

    cdp(&mut ctx, 2, "Runtime.evaluate", json!({
        "expression": "document.getElementById('short').value='x'; document.getElementById('area').value='x'; document.getElementById('short').focus()"
    }), "validation-4").await;
    let initial = cdp(&mut ctx, 3, "Runtime.evaluate", json!({
        "expression": "JSON.stringify([document.getElementById('short').validity.tooShort,document.getElementById('long').validity.tooLong,document.getElementById('area').validity.tooShort])",
        "returnByValue": true
    }), "validation-4").await;
    let initial: Value = serde_json::from_str(initial["result"]["value"].as_str().unwrap()).unwrap();

    cdp(&mut ctx, 4, "Input.insertText", json!({"text":"y"}), "validation-4").await;
    cdp(&mut ctx, 5, "Runtime.evaluate", json!({
        "expression": "document.getElementById('long').focus()"
    }), "validation-4").await;
    cdp(&mut ctx, 6, "Input.insertText", json!({"text":"c"}), "validation-4").await;
    cdp(&mut ctx, 7, "Runtime.evaluate", json!({
        "expression": "document.getElementById('long').value='longer'; document.getElementById('area').focus()"
    }), "validation-4").await;
    cdp(&mut ctx, 8, "Input.insertText", json!({"text":"z"}), "validation-4").await;
    let edited = cdp(&mut ctx, 9, "Runtime.evaluate", json!({
        "expression": "JSON.stringify([document.getElementById('short').validity.tooShort,document.getElementById('long').validity.tooLong,document.getElementById('area').validity.tooShort])",
        "returnByValue": true
    }), "validation-4").await;
    let edited: Value = serde_json::from_str(edited["result"]["value"].as_str().unwrap()).unwrap();

    cdp(&mut ctx, 10, "Runtime.evaluate", json!({
        "expression": "document.getElementById('f').reset(); document.getElementById('area').value='x';"
    }), "validation-4").await;
    let reset = cdp(&mut ctx, 11, "Runtime.evaluate", json!({
        "expression": "JSON.stringify([document.getElementById('short').validity.tooShort,document.getElementById('long').validity.tooLong,document.getElementById('area').validity.tooShort])",
        "returnByValue": true
    }), "validation-4").await;
    let reset: Value = serde_json::from_str(reset["result"]["value"].as_str().unwrap()).unwrap();

    assert_eq!(initial, json!([false, false, false]));
    assert_eq!(edited, json!([true, true, true]));
    assert_eq!(reset, json!([false, false, false]));
}

