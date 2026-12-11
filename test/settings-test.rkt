#lang racket

(require racket/file
         "../lib/settings.rkt")

(define (check label expected actual)
  (unless (equal? expected actual)
    (error 'settings-test "~a: expected ~s, got ~s" label expected actual)))

(define directory (make-temporary-file "netassist-settings-~a" 'directory))
(define path (build-path directory "settings.json"))
(dynamic-wind
 void
 (lambda ()
   (define saved (settings-save! (hasheq 'refresh-seconds 3 'dns "1.1.1.1"
                                        'auto-diagnose #t) path))
   (check "refresh normalized" 3 (hash-ref saved 'refresh-seconds))
   (define-values (loaded _) (settings-load path))
   (check "saved value roundtrip" "1.1.1.1" (hash-ref loaded 'dns))
   (check "boolean roundtrip" #t (hash-ref loaded 'auto-diagnose))
   (check "system DNS allowed" "system" (hash-ref (normalize-settings (hasheq 'dns "system")) 'dns))
   (check "invalid DNS falls back" "system" (hash-ref (normalize-settings (hasheq 'dns "bad/name")) 'dns))
   (call-with-output-file path #:exists 'truncate (lambda (out) (display "{broken" out)))
   (define-values (recovered message) (settings-load path))
   (check "corrupt file recovers" "system" (hash-ref recovered 'dns))
   (check "corruption reported" #t (string? message))
   (check "corrupt backup retained" #t (file-exists? (string->path (format "~a.corrupt" path)))))
 (lambda () (delete-directory/files directory)))
(displayln "7 settings checks passed.")
