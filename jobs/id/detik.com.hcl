job "detik.com" {
  title      = "detikNews"
  lang       = "id"
  schedule   = "44 13 * * *"
  domains    = ["news.detik.com"]
  start_urls = ["https://news.detik.com/rss", "https://news.detik.com/berita/rss"]

  rule {
    id            = "feeds"
    hosts         = ["news.detik.com"]
    allow         = ["^/([a-z-]+/)?rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["news.detik.com"]
    allow         = ["^/[a-z-]+/d-\\d+/[a-z0-9-]+$"]
    deny          = ["^/(foto-news|video|infografis|x)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.detail__title"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].headline"
        priority = 2
      }
      selector {
        kind  = "attr"
        value = "meta[property='og:title']@content"
      }
    }

    prop "description" {
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].description"
        priority = 2
      }
      selector {
        kind  = "attr"
        value = "meta[name='description']@content"
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".detail__body-text p:not(.para_caption)"
        priority = 2
      }
      selector {
        kind  = "css"
        value = "article p"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author.name"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='dtk:author']@content"
        priority = 2
        transform "split" {
          on = ","
        }
      }
      selector {
        kind  = "attr"
        value = "meta[name='author']@content"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind  = "attr"
        value = "meta[name='publishdate']@content"
        transform "date" {
          format   = "%Y/%m/%d %H:%M:%S"
          timezone = "+07:00"
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].dateModified"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind  = "attr"
        value = "meta[property='article:modified_time']@content"
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
