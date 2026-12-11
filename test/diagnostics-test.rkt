#lang racket

(require json
         "../lib/diagnostics.rkt")

(define fixtures
  (call-with-input-file "fixtures/golden.json" read-json))

(define checks-run 0)
(define failures 0)

(define (check label expected actual)
  (set! checks-run (add1 checks-run))
  (unless (equal? expected actual)
    (set! failures (add1 failures))
    (eprintf "FAIL: ~a
  expected: ~s
  actual:   ~s
" label expected actual)))

(define (check-true label value)
  (check label #t (and value #t)))

(define (test-case name thunk)
  (with-handlers ([exn:fail?
                   (lambda (error)
                     (set! failures (add1 failures))
                     (eprintf "FAIL: ~a raised ~a
" name (exn-message error)))])
    (thunk)))

(define (response-result response)
  (hash-ref response 'result))

(define (action-types response)
  (map (lambda (item) (hash-ref item 'action_type))
       (hash-ref (response-result response) 'recommendations)))

(test-case
 "golden scenarios match the original Rust behavior"
 (lambda ()
   (for ([fixture (in-list fixtures)])
     (define name (hash-ref fixture 'name))
     (define response (process-request (hash-ref fixture 'request)))
     (check-true name (hash-ref response 'ok))
     (define result (response-result response))
     (check name (hash-ref fixture 'overall_status) (hash-ref result 'overall_status))
     (check name (hash-ref fixture 'problem_checks) (hash-ref result 'problem_checks))
     (check name (hash-ref fixture 'action_types) (action-types response))
     (check name (hash-ref fixture 'hints_count) (length (hash-ref result 'hints))))))

(test-case
 "recommendations are ordered by risk then priority and capped at three"
 (lambda ()
   (define response (process-request (hash-ref (list-ref fixtures 4) 'request)))
   (define actions (hash-ref (response-result response) 'recommendations))
   (check "three actions maximum" 3 (length actions))
   (check "risk order" '("low" "medium" "medium")
         (map (lambda (item) (hash-ref item 'risk)) actions))
   (check "disruptive stack reset is excluded" #f
         (and (member "reset_network_stack" (action-types response)) #t))))

(test-case
 "zero millisecond control latency counts as working"
 (lambda ()
   (define request (hash-ref (list-ref fixtures 0) 'request))
   (define modified
     (hash-set request 'checks
               (hash-set (hash-ref request 'checks) 'dns_resolution
                         (hasheq "status" "fail"
                                 "details" (hasheq "server_source" "system"
                                                    "control_latency_ms" 0)))))
   (check "zero is valid latency" '("flush_dns_cache" "switch_dns")
         (action-types (process-request modified)))))

(test-case
 "non-system resolver does not trigger resolver switch"
 (lambda ()
   (define request (hash-ref (list-ref fixtures 0) 'request))
   (define modified
     (hash-set request 'checks
               (hash-set (hash-ref request 'checks) 'dns_resolution
                         (hasheq "status" "fail"
                                 "details" (hasheq "server_source" "public"
                                                    "control_latency_ms" 12)))))
   (check "public resolver does not imply system resolver failure"
         '("flush_dns_cache") (action-types (process-request modified)))))

(test-case
 "platform-specific reset description is retained"
 (lambda ()
   (define windows-request (hash-ref (list-ref fixtures 5) 'request))
   (define gateway-request
     (hash-set windows-request 'checks
               (hash-set (hash-ref windows-request 'checks) 'network_connectivity
                         (hasheq "status" "fail" "details" (hasheq)))))
   (define response (process-request gateway-request))
   (define reset
     (for/first ([item (in-list (hash-ref (response-result response) 'recommendations))]
                 #:when (equal? (hash-ref item 'action_type) "reset_network_stack"))
       item))
   (check "Windows reset mentions Winsock" #t
         (and reset (string-contains? (hash-ref reset 'description) "Winsock")))))

(define (rejects? request)
  (with-handlers ([exn:fail:user? (lambda (_) #t)])
    (process-request request)
    #f))

(test-case
 "invalid requests are rejected"
 (lambda ()
   (define valid (hash-ref (list-ref fixtures 0) 'request))
   (check "non-object" #t (rejects? (hasheq)))
   (check 'version #t (rejects? (hash-set valid 'version 2)))
   (check 'platform #t (rejects? (hash-set valid 'platform "plan9")))
   (check "unknown action" #t (rejects? (hash-set valid 'supported '("unknown"))))
   (check "unknown status" #t
         (rejects?
          (hash-set valid 'checks
                    (hash-set (hash-ref valid 'checks) 'dns_resolution
                              (hasheq "status" "unknown" "details" (hasheq))))))
   (check "missing details" #t
         (rejects?
          (hash-set valid 'checks
                    (hash-set (hash-ref valid 'checks) 'dns_resolution
                              (hasheq "status" "fail")))))))

(if (zero? failures)
    (printf "~a checks passed.
" checks-run)
    (begin
      (eprintf "~a of ~a checks failed.
" failures checks-run)
      (exit 1)))
