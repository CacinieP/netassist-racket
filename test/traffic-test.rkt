#lang racket

(require json
         racket/date
         racket/file
         racket/list
         racket/string
         "../lib/traffic-store.rkt"
         "../lib/reports.rkt")

(define checks-run 0)
(define failures 0)

(define (check label expected actual)
  (set! checks-run (add1 checks-run))
  (unless (equal? expected actual)
    (set! failures (add1 failures))
    (eprintf "FAIL: ~a\n  expected: ~s\n  actual:   ~s\n" label expected actual)))

(define (check-number label expected actual)
  (set! checks-run (add1 checks-run))
  (unless (and (number? actual) (= expected actual))
    (set! failures (add1 failures))
    (eprintf "FAIL: ~a\n  expected: ~s\n  actual:   ~s\n" label expected actual)))

(define (check-true label value)
  (check label #t (and value #t)))

(define (check-raises label predicate thunk)
  (set! checks-run (add1 checks-run))
  (define raised?
    (with-handlers ([exn:fail? (lambda (error) (predicate error))])
      (thunk)
      #f))
  (unless raised?
    (set! failures (add1 failures))
    (eprintf "FAIL: ~a did not raise the expected exception\n" label)))

(define (test-case name thunk)
  (with-handlers ([exn:fail?
                   (lambda (error)
                     (set! failures (add1 failures))
                     (eprintf "FAIL: ~a raised ~a\n" name (exn-message error)))])
    (thunk)))

(define (with-store thunk)
  (define directory (make-temporary-file "netassist-traffic-~a" #f))
  (delete-file directory)
  (make-directory directory)
  (dynamic-wind
   (lambda () (thunk directory))
   (lambda ()
     (when (directory-exists? directory)
       (delete-directory/files directory)))
   (lambda () (void))))

(define (epoch-ms year month day hour minute second)
  (* 1000 (find-seconds second minute hour day month year #t)))

(define (snapshot timestamp rx tx [interface "en0"])
  (hasheq 'timestamp_ms timestamp
          'traffic (hasheq 'rx_bytes rx 'tx_bytes tx)
          'default_gateway (if interface (hasheq 'interface interface) #f)))

(define (write-text-file path text)
  (call-with-output-file path (lambda (output) (display text output))
                        #:exists 'truncate))

(define (local-day-string timestamp-ms)
  (define d (seconds->date (/ timestamp-ms 1000)))
  (format "traffic-~a-~a-~a.json"
          (date-year d)
          (~r (date-month d) #:min-width 2 #:pad-string "0")
          (~r (date-day d) #:min-width 2 #:pad-string "0")))

(define (check-values label actual expected)
  (define actual-list (call-with-values (lambda () actual) (lambda args args)))
  (define expected-list (call-with-values (lambda () expected) (lambda args args)))
  (check label expected-list actual-list))

(define (base-time) (epoch-ms 2026 5 15 12 0 0))

(test-case
 "empty store and directory override"
 (lambda ()
   (with-store
    (lambda (directory)
      (check "resolved override" directory (traffic-store-dir #:directory directory))
      (check "empty samples" '() (traffic-samples #:directory directory))
      (check "empty summary"
             (hasheq 'rx_bytes 0 'tx_bytes 0 'sample_count 0
                     'start_time #f 'end_time #f)
             (traffic-summary #:directory directory))
      (check "reads do not create files" '() (directory-list directory))
      (check-raises "invalid span" exn:fail:user?
                    (lambda () (traffic-summary 'year #:directory directory)))))))

(test-case
 "normal samples compute exact interval deltas and millisecond rates"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (define first (record-traffic-sample! (snapshot t 1000 2000) #:directory directory))
      (define second (record-traffic-sample! (snapshot (+ t 1000) 2000 3000)
                                             #:directory directory))
      (define third (record-traffic-sample! (snapshot (+ t 3000) 3000 4000)
                                            #:directory directory))
      (check "first baseline bytes" 0 (hash-ref first 'rx_bytes))
      (check "one-second delta" 1000 (hash-ref second 'rx_bytes))
      (check "one-second rx rate" 8000 (hash-ref second 'rx_bps))
      (check "one-second tx rate" 8000 (hash-ref second 'tx_bps))
      (check "two-second delta" 1000 (hash-ref third 'tx_bytes))
      (check "two-second rate" 4000 (hash-ref third 'rx_bps))
      (check "recorded history is immutable and ordered"
             (list first second third)
             (traffic-samples #:directory directory))
      (check "summary"
             (hasheq 'rx_bytes 2000 'tx_bytes 2000 'sample_count 3
                     'start_time t 'end_time (+ t 3000))
             (traffic-summary #:directory directory))
      (define raw (read-json (open-input-file
                              (build-path directory (local-day-string t)))))
      (check "versioned daily file" 1 (hash-ref raw 'version))
      (check "daily sample count" 3 (length (hash-ref raw 'samples)))
      (check "interface baseline saved"
             3000 (hash-ref (hash-ref (hash-ref raw 'interfaces) 'interface:en0) 'rx_bytes))))))

(test-case
 "counter resets establish a fresh baseline without negative deltas"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (record-traffic-sample! (snapshot t 10000 20000) #:directory directory)
      (define reset (record-traffic-sample! (snapshot (+ t 1000) 10 20)
                                            #:directory directory))
      (define after (record-traffic-sample! (snapshot (+ t 2000) 110 220)
                                            #:directory directory))
      (check "reset rx delta" 0 (hash-ref reset 'rx_bytes))
      (check "reset tx delta" 0 (hash-ref reset 'tx_bytes))
      (check "reset rate" 0 (hash-ref reset 'rx_bps))
      (check "post-reset rx delta" 100 (hash-ref after 'rx_bytes))
      (check "post-reset tx delta" 200 (hash-ref after 'tx_bytes))
      (check "all deltas nonnegative"
             #t (andmap (lambda (sample)
                          (and (>= (hash-ref sample 'rx_bytes) 0)
                               (>= (hash-ref sample 'tx_bytes) 0)))
                        (traffic-samples #:directory directory)))))))

(test-case
 "interface switches preserve separate baselines"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (record-traffic-sample! (snapshot t 1000 1000 "en0") #:directory directory)
      (define on-b (record-traffic-sample! (snapshot (+ t 1000) 9000 9000 "utun1")
                                           #:directory directory))
      (define back-a (record-traffic-sample! (snapshot (+ t 2000) 2000 2000 "en0")
                                             #:directory directory))
      (define again-b (record-traffic-sample! (snapshot (+ t 3000) 9500 9500 "utun1")
                                              #:directory directory))
      (check "new interface starts at zero" 0 (hash-ref on-b 'rx_bytes))
      (check "returning interface uses its own baseline" 1000 (hash-ref back-a 'rx_bytes))
      (check "other interface baseline survived" 500 (hash-ref again-b 'rx_bytes))
      (check "aggregate has no negative or inflated switch delta" 1500
             (hash-ref (traffic-summary #:directory directory) 'rx_bytes))))))

(test-case
 "baselines survive date-file rollover"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (* 1000 (find-seconds 59 59 23 15 5 2026 #f)))
      (record-traffic-sample! (snapshot t 100 200) #:directory directory)
      (define next (record-traffic-sample! (snapshot (+ t 2000) 300 400)
                                           #:directory directory))
      (check "cross-date delta" 200 (hash-ref next 'rx_bytes))
      (check "cross-date rate" 800 (hash-ref next 'rx_bps))
      (check "one file per UTC date" 2 (length (directory-list directory)))
      (check "all dates retained" 2 (length (traffic-samples #:directory directory)))))))

(test-case
 "null gateway and duplicate timestamps are valid observations"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (define first (record-traffic-sample! (snapshot t 100 200 #f)
                                            #:directory directory))
      (define duplicate (record-traffic-sample! (snapshot t 125 250 #f)
                                                #:directory directory))
      (check "null gateway baseline" 0 (hash-ref first 'rx_bytes))
      (check "duplicate timestamp preserves delta" 25 (hash-ref duplicate 'rx_bytes))
      (check "duplicate timestamp has zero rate" 0 (hash-ref duplicate 'rx_bps))
      (check "null gateway samples retained" 2
             (length (traffic-samples #:directory directory)))))))

(test-case
 "corrupted days are isolated with diagnostics and valid neighbors survive"
 (lambda ()
   (with-store
    (lambda (directory)
      (define utc-noon (lambda (day)
                         (* 1000 (find-seconds 0 0 12 day 5 2026 #f))))
      (define before-time (utc-noon 14))
      (define t (utc-noon 15))
      (define after-time (utc-noon 16))
      (record-traffic-sample! (snapshot before-time 100 200) #:directory directory)
      (record-traffic-sample! (snapshot after-time 300 400) #:directory directory)
      (define file (build-path directory (local-day-string t)))
      (write-text-file file "{\"broken\":")
      (define damaged (file->bytes file))
      (check "valid samples before and after corruption remain readable"
             (list before-time after-time)
             (map (lambda (sample) (hash-ref sample 'timestamp_ms))
                  (traffic-samples #:directory directory)))
      (define corruptions (traffic-corruptions #:directory directory))
      (check "one corrupted day reported" 1 (length corruptions))
      (define backup (hash-ref (first corruptions) 'backup))
      (check "source bytes unchanged" damaged (file->bytes file))
      (check "recoverable backup bytes match" damaged (file->bytes backup))
      (check "diagnostic identifies source" file (hash-ref (first corruptions) 'file))
      (check-raises "corrupted day cannot be overwritten" exn:fail:user?
                    (lambda ()
                      (record-traffic-sample! (snapshot t 500 600)
                                              #:directory directory)))
      (check "source still unchanged after rejected write" damaged (file->bytes file))
      (define report (build-path directory "reports" "history.json"))
      (export-traffic report 'json 'all #:directory directory)
      (define exported (read-json (open-input-file report)))
      (check "export survives corruption" 2 (length (hash-ref exported 'samples)))
      (check "export discloses corruption" 1 (length (hash-ref exported 'corruptions)))))))

(test-case
 "invalid snapshots and out-of-order writes leave history unchanged"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (record-traffic-sample! (snapshot t 100 200) #:directory directory)
      (define before (traffic-samples #:directory directory))
      (check-raises "negative counter" exn:fail:user?
                    (lambda ()
                      (record-traffic-sample! (snapshot (+ t 1000) -1 2)
                                              #:directory directory)))
      (check-raises "bad gateway" exn:fail:user?
                    (lambda ()
                      (record-traffic-sample! (hasheq 'timestamp_ms (+ t 1000)
                                                     'traffic (hasheq 'rx_bytes 1
                                                                      'tx_bytes 2)
                                                     'default_gateway (hasheq))
                                              #:directory directory)))
      (check-raises "out-of-order timestamp" exn:fail:user?
                    (lambda ()
                      (record-traffic-sample! (snapshot (- t 1000) 0 0)
                                              #:directory directory)))
      (check "history unchanged after rejected writes" before
             (traffic-samples #:directory directory))))))

(test-case
 "day week month and all use local calendar boundaries without gap guessing"
 (lambda ()
   (with-store
    (lambda (directory)
      (define times
        (list (epoch-ms 2026 5 31 23 59 0)
              (epoch-ms 2026 6 1 0 0 0)
              (epoch-ms 2026 6 14 23 59 0)
              (epoch-ms 2026 6 15 0 0 0)
              (epoch-ms 2026 6 16 23 59 0)
              (epoch-ms 2026 6 17 0 0 0)
              (epoch-ms 2026 6 17 12 0 0)
              (epoch-ms 2026 6 17 12 0 1)))
      (for ([timestamp (in-list times)] [index (in-range 8)])
        (record-traffic-sample! (snapshot timestamp (* 100 (add1 index))
                                          (* 200 (add1 index)))
                                #:directory directory))
      (define (totals span)
        (define summary (traffic-summary span #:directory directory))
        (list (hash-ref summary 'sample_count)
              (hash-ref summary 'rx_bytes)
              (hash-ref summary 'start_time)
              (hash-ref summary 'end_time)))
      (check-values "month totals" (totals 'month)
                    (list 7 600 (second times) (last times)))
      (check-values "week totals" (totals 'week)
                    (list 5 400 (fourth times) (last times)))
      (check-values "day totals" (totals 'day)
                    (list 3 200 (sixth times) (last times)))
      (check-values "all totals" (totals 'all)
                    (list 8 700 (first times) (last times)))
      (check "period boundary first sample is baseline only" 0
             (hash-ref (first (traffic-samples 'day #:directory directory)) 'rx_bytes))
      (check "all history remains available" 8
             (length (traffic-samples 'all #:directory directory)))))))

(test-case
 "history has no retention cap"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (for ([index (in-range 205)])
        (record-traffic-sample! (snapshot (+ t (* index 1000)) index index)
                                #:directory directory))
      (check "all 205 observations retained" 205
             (length (traffic-samples #:directory directory)))
      (check "summary includes every observation" 205
             (hash-ref (traffic-summary #:directory directory) 'sample_count))))))

(test-case
 "CSV and JSON traffic exports round-trip and diagnostics preserve JSON types"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (record-traffic-sample! (snapshot t 0 0) #:directory directory)
      (record-traffic-sample! (snapshot (+ t 1000) 125 250) #:directory directory)
      (record-traffic-sample! (snapshot (+ t 4000) 126 251) #:directory directory)
      (define output-directory (build-path directory "nested" "reports"))
      (define json-path (build-path output-directory "traffic.json"))
      (define csv-path (build-path output-directory "traffic.csv"))
      (export-traffic json-path 'json 'all #:directory directory)
      (export-traffic csv-path 'csv 'all #:directory directory)
      (check-true "export creates missing parents" (file-exists? json-path))
      (define exported-json (read-json (open-input-file json-path)))
      (check "JSON span" "all" (hash-ref exported-json 'span))
      (check "JSON summary round-trip"
             (traffic-summary #:directory directory)
             (hash-ref exported-json 'summary))
      (check "JSON samples round-trip"
             (traffic-samples #:directory directory)
             (hash-ref exported-json 'samples))
      (define csv-lines (string-split (file->string csv-path) "\n"))
      (check "CSV header"
             "timestamp_ms,rx_bps,tx_bps,rx_bytes,tx_bytes" (first csv-lines))
      (check "CSV row count" 4 (length csv-lines))
      (define csv-data
        (for/list ([line (in-list (rest csv-lines))])
          (map string->number (string-split line ","))))
      (check "CSV timestamp round-trip" (list t (+ t 1000) (+ t 4000))
             (map first csv-data))
      (check "CSV byte totals round-trip" '(0 125 1)
             (map fourth csv-data))
      (check-number "CSV fractional rate round-trip"
                    (hash-ref (third (traffic-samples #:directory directory)) 'rx_bps)
                    (second (third csv-data)))
      (define diagnostics-path (build-path output-directory "diagnostics.json"))
      (export-diagnostics diagnostics-path
                          (hasheq 'ok #t
                                  "" 17
                                  "a/b:~,中文" 23
                                  'result (hasheq 'message "网络, 正常"
                                                  'optional 'null
                                                  'hints '("a" "b"))))
      (define diagnostics (read-json (open-input-file diagnostics-path)))
      (check "diagnostic boolean" #t (hash-ref diagnostics 'ok))
      (check "diagnostic nested text" "网络, 正常"
             (hash-ref (hash-ref diagnostics 'result) 'message))
      (check "diagnostic empty string key" 17
             (hash-ref diagnostics (string->symbol "")))
      (check "diagnostic special string key" 23
             (hash-ref diagnostics (string->symbol "a/b:~,中文")))
      (check "diagnostic JSON null" (json-null)
             (hash-ref (hash-ref diagnostics 'result) 'optional))
      (check "diagnostic array" '("a" "b")
             (hash-ref (hash-ref diagnostics 'result) 'hints))))))

(test-case
 "failed exports preserve existing destination files"
 (lambda ()
   (with-store
    (lambda (directory)
      (define t (base-time))
      (record-traffic-sample! (snapshot t 100 200) #:directory directory)
      (define path (build-path directory "existing.json"))
      (write-text-file path "original bytes")
      (check-raises "invalid format" exn:fail:user?
                    (lambda () (export-traffic path 'xml 'all #:directory directory)))
      (check "format failure preserves destination" "original bytes" (file->string path))
      (check-raises "invalid diagnostics value" exn:fail:user?
                    (lambda ()
                      (export-diagnostics path (hasheq 'bad (open-input-string "x")))))
      (check "diagnostics failure preserves destination" "original bytes"
             (file->string path))
      (check "temporary files are cleaned up"
             (sort (map (lambda (p) (path->string (file-name-from-path p)))
                       (directory-list directory))
                   string<?)
             (sort (list (local-day-string t) "existing.json") string<?))))))

(printf "~a checks, ~a failures\n" checks-run failures)
(when (> failures 0)
  (exit 1))
