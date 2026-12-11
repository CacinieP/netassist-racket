#lang racket

(require json
         "diagnostics.rkt")

(define (error-response message)
  (hasheq 'ok #f
          'error (hasheq 'code "invalid_request" 'message message)))

(define (demo-request)
  (hasheq 'version 1
          'platform "macos"
          'supported (map symbol->string all-supported-actions)
          'checks
          (hasheq "network_connectivity" (hasheq "status" "pass" "details" (hasheq))
                  "ip_configuration" (hasheq "status" "pass" "details" (hasheq))
                  "dns_resolution" (hasheq "status" "fail"
                                            "details" (hasheq "server_source" "system"
                                                              "control_latency_ms" 12.0))
                  "network_quality" (hasheq "status" "pass" "details" (hasheq)))))

(define (run input)
  (with-handlers ([exn:fail?
                   (lambda (error)
                     (define response (error-response (exn-message error)))
                     (write-json response)
                     (newline)
                     2)])
    (write-json (process-request input))
    (newline)
    0))

(define (main)
  (with-handlers ([exn:fail?
                   (lambda (error)
                     (write-json (error-response (exn-message error)))
                     (newline)
                     (exit 2))])
    (define arguments (vector->list (current-command-line-arguments)))
    (cond
      [(and (= (length arguments) 1) (equal? (first arguments) "--demo"))
       (exit (run (demo-request)))]
      [(null? arguments)
       (exit (run (read-json)))]
      [else
       (write-json (error-response "usage: racket lib/main.rkt [--demo] < request.json"))
       (newline)
       (exit 2)])))

(main)
