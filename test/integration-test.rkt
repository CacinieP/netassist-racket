#lang racket

(require (file "../lib/orchestrator.rkt")
         "../lib/sidecar.rkt"
         racket/system)

(define checks-run 0)
(define failures 0)

(define (check label expected actual)
  (set! checks-run (add1 checks-run))
  (unless (equal? expected actual)
    (set! failures (add1 failures))
    (eprintf "FAIL: ~a\n  expected: ~s\n  actual:   ~s\n" label expected actual)))

(define (check-raises label thunk)
  (define raised?
    (with-handlers ([exn:fail? (lambda (_) #t)])
      (thunk)
      #f))
  (check label #t raised?))

(define (run-tests)
  (dynamic-wind
   void
   (lambda ()
     (start-sidecar! "test/mock-sidecar.rkt"
                     #:command-prefix (list (find-executable-path (find-system-path 'exec-file))))
     (check "running after start" #t (sidecar-running?))
     (define snapshot (orchestrator-snapshot))
     (check "hostname" "test-host" (hash-ref snapshot 'hostname))
     (check "rx bytes" 100 (hash-ref (hash-ref snapshot 'traffic) 'rx_bytes))
     (define evaluation (orchestrator-evaluate "8.8.8.8"))
     (define request (hash-ref evaluation 'request))
     (define response (hash-ref evaluation 'response))
     (check "platform" "macos" (hash-ref request 'platform))
     (check "protocol version" 1 (hash-ref request 'version))
     (check "rule response ok" #t (hash-ref response 'ok))
     (define result (hash-ref response 'result))
     (check "recommendations" '("flush_dns_cache" "switch_dns")
           (map (lambda (item) (hash-ref item 'action_type))
                (hash-ref result 'recommendations)))
     (check "repair delegation" #t
           (hash-ref (orchestrator-repair "flush_dns_cache") 'executed))
     (check-raises "unknown repair is rejected"
                  (lambda () (orchestrator-repair "arbitrary"))))
   (lambda () (stop-orchestrator!)))
  (check "stopped" #f (sidecar-running?))
  (check-raises "snapshot while stopped" orchestrator-snapshot)
  (define (restart-cycle)
    (dynamic-wind
     void
     (lambda ()
       (start-sidecar! "test/mock-sidecar.rkt"
                       #:command-prefix (list (find-executable-path (find-system-path 'exec-file))))
       (unless (equal? "test-host" (hash-ref (orchestrator-snapshot) 'hostname))
         (error 'integration-test "unexpected mock snapshot")))
     (lambda () (stop-sidecar!))))
  (check "repeated start/request/shutdown cycles" #t
        (for/and ([cycle (in-range 5)])
          (with-handlers ([exn:fail? (lambda (_) #f)])
            (restart-cycle)
            #t)))
  (if (zero? failures)
      (printf "~a integration checks passed.\n" checks-run)
      (begin
        (eprintf "~a of ~a integration checks failed.\n" failures checks-run)
        (exit 1))))

(run-tests)
