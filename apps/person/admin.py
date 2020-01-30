from django.contrib import admin

from .models import Person, Address, NationalID, Email, Username

class UsernameInline(admin.TabularInline):
    model = Username
    fk_name = "person"


class EmailInline(admin.TabularInline):
    model = Email
    fk_name = "person"


class AddressInline(admin.TabularInline):
    model = Address
    fk_name = "person"


class NationalIDInline(admin.TabularInline):
    model = NationalID
    fk_name = "person"


@admin.register(Person)
class PersonAdmin(admin.ModelAdmin):
    list_display = ('full_name', 'dob')
    actions = ['scan']
    inlines = [
        UsernameInline,
        NationalIDInline,
        AddressInline,
        EmailInline,
    ]

    def scan(self, request, queryset):
        # queryset.save()
        pass
    scan.short_description = 'Scan the Internet for user\'s information'
