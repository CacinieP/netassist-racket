#lang racket

(require json
         "orchestrator.rkt"
         "sidecar.rkt")

(define (usage)
  (displayln "Usage: netassist-cli <snapshot|diagnose|capabilities|repair> [options]")
  (displayln "  --sidecar PATH       Sidecar executable (or NETASSIST_SIDECAR)")
  (displayln "  --dns ADDRESS        DNS server for diagnose (default system)")
  (displayln "  --action ACTION      Required for repair")
  (displayln "  --interface NAME     Adapter/service for repair (when required)")
  (displayln "  --targets IP1,IP2    DNS servers for switch_dns")
  (displayln "  --enabled BOOL       IPv6 state: true or false")
  (displayln "  --allow-system-changes  Explicit consent for repair execution"))

(define (parse-arguments args)
  (let loop ([remaining args] [options (hasheq 'command #f 'dns "system"
                                          'sidecar #f 'action #f 'interface #f
                                          'targets #f 'enabled #f 'consent #f)])
    (cond
      [(null? remaining) options]
      [(equal? (car remaining) "--allow-system-changes")
       (loop (cdr remaining) (hash-set options 'consent #t))]
      [(and (pair? (cdr remaining))
           (member (car remaining) '("--sidecar" "--dns" "--action"
                                  "--interface" "--targets" "--enabled")))
       (define key (case (car remaining)
                     [("--sidecar") 'sidecar]
                     [("--dns") 'dns]
                     [("--action") 'action]
                     [("--interface") 'interface]
                     [("--targets") 'targets]
                     [else 'enabled]))
       (define value (cadr remaining))
       (define converted
         (case key
           [(enabled)
            (cond [(equal? value "true") #t]
                  [(equal? value "false") #f]
                  [else (error 'parse-arguments "--enabled expects true or false")])]
           [(targets) (string-split value ",")]
           [else value]))
       (loop (cddr remaining) (hash-set options key converted))]
      [(and (not (hash-ref options 'command))
            (not (string-prefix? (car remaining) "--")))
       (loop (cdr remaining) (hash-set options 'command (car remaining)))]
      [else (error 'parse-arguments "unknown or incomplete argument: ~a" (car remaining))])))

(define (emit value)
  (write-json value)
  (newline)
  (flush-output))

(define (run options)
  (define command (hash-ref options 'command))
  (define sidecar (hash-ref options 'sidecar))
  (start-orchestrator! sidecar)
  (dynamic-wind
   void
   (lambda ()
     (define result
       (case command
         [("snapshot") (orchestrator-snapshot)]
         [("diagnose")
          (define dns (hash-ref options 'dns))
          (orchestrator-evaluate (if (equal? dns "system") #f dns))]
         [("capabilities") (orchestrator-capabilities)]
         [("repair")
          (unless (hash-ref options 'consent)
            (error 'run "repair requires --allow-system-changes after user confirmation"))
          (orchestrator-repair
           (hash-ref options 'action)
           (hasheq 'interface (hash-ref options 'interface)
                   'targets (hash-ref options 'targets)
                   'enabled (hash-ref options 'enabled))) ]
         [else (error 'run "unknown command: ~a" command)]))
     (emit (hasheq 'ok #t 'result result)))
   (lambda () (stop-orchestrator!))))

(module+ main
  (define args (vector->list (current-command-line-arguments)))
  (with-handlers ([sidecar-error?
                  (lambda (error)
                    (emit (hasheq 'ok #f
                                    'error (hasheq 'code (sidecar-error-code error)
                                                   'message (exn-message error))))
                    (exit 2))]
                 [exn:fail?
                  (lambda (error)
                    (emit (hasheq 'ok #f
                                    'error (hasheq 'code "operation_failed"
                                                   'message (exn-message error))))
                    (exit 2))])
    (if (or (null? args) (equal? (car args) "--help") (equal? (car args) "-h"))
        (usage)
        (run (parse-arguments args)))))
