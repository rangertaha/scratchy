from django.contrib import admin
from .models import EmailService

class EmailServiceAdmin(admin.ModelAdmin):
    pass
admin.site.register(EmailService, EmailServiceAdmin)
